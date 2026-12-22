//! Generic Interrupt Controller v3 (GICv3).
//!
//! <https://developer.arm.com/documentation/ihi0069/latest/>
use core::arch::asm;
use core::hint::spin_loop;
use core::ptr;

use super::Gic;
use super::IPI_INTID;
use super::IntId;
use super::SPI_BASE;
use super::SPURIOUS_INTID;
use super::TriggerMode;
use crate::address::PAddr;
use crate::address::VAddr;
use crate::arch::NUM_CPUS_MAX;
use crate::arch::paddr2vaddr;
use crate::cpuvar::CpuId;

const GICD_CTLR: usize = 0x0000;
const GICD_IROUTER: usize = 0x6000;
const GICR_TYPER: usize = 0x0008;
const GICR_WAKER: usize = 0x0014;

const IGROUPR: usize = 0x0080;
const ISENABLER: usize = 0x0100;
const IPRIORITYR: usize = 0x0400;
const ICFGR: usize = 0x0c00;

const GICD_CTLR_ENABLE_GRP1: u32 = 1 << 1;
const GICD_CTLR_ARE: u32 = 1 << 4;
const GICD_CTLR_RWP: u32 = 1 << 31;
const GICR_TYPER_VLPIS: u64 = 1 << 1;
const GICR_TYPER_LAST: u64 = 1 << 4;
const GICR_WAKER_PROCESSOR_SLEEP: u32 = 1 << 1;
const GICR_WAKER_CHILDREN_ASLEEP: u32 = 1 << 2;
const ICC_SRE_SRE: u64 = 1 << 0;

/// The size of a frame in the redistributor.
const GICR_FRAME_SIZE: usize = 0x10000;

/// The affinity (see `mpidr_el1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Affinity(u64);

impl Affinity {
    /// Reads the affinity of the current CPU.
    fn current() -> Self {
        let mpidr: u64;
        unsafe {
            asm!("mrs {}, mpidr_el1", out(reg) mpidr);
        }

        Self(mpidr & 0xff_00ff_ffff)
    }

    /// Extracts the affinity from `GICR_TYPER`.
    const fn from_gicr_typer(typer: u64) -> Self {
        // Convert into the mpidr's format.
        let aff3 = typer >> 56;
        let aff2_to_aff0 = (typer >> 32) & 0xff_ffff;
        Self((aff3 << 32) | aff2_to_aff0)
    }

    const fn as_u64(&self) -> u64 {
        self.0
    }

    const fn aff0(&self) -> u8 {
        (self.0 & 0xff) as u8
    }

    const fn aff1(&self) -> u8 {
        ((self.0 >> 8) & 0xff) as u8
    }

    const fn aff2(&self) -> u8 {
        ((self.0 >> 16) & 0xff) as u8
    }

    const fn aff3(&self) -> u8 {
        (self.0 >> 32) as u8
    }
}

/// The IPI destination, in the `icc_sgi1r_el1` format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTarget(u64);

impl CpuTarget {
    const NONE: Self = Self(0);

    const fn new(affinity: Affinity) -> Self {
        let aff0 = affinity.aff0() as u64;
        let aff1 = affinity.aff1() as u64;
        let aff2 = affinity.aff2() as u64;
        let aff3 = affinity.aff3() as u64;

        let target_list = 1 << (aff0 % 16);
        let range = aff0 / 16;
        Self((aff3 << 48) | (range << 44) | (aff2 << 32) | (aff1 << 16) | target_list)
    }

    const fn to_sgir(self, intid: IntId) -> u64 {
        let intid = (intid.as_u32() as u64) << 24;
        self.0 | intid
    }
}

/// GICv3 device driver.
pub(super) struct GicV3 {
    gicd: VAddr,
    /// The redistributors of all CPUs.
    gicr: VAddr,
    bsp_affinity: Affinity,
    /// Indexed by CPU ID.
    cpu_targets: [CpuTarget; NUM_CPUS_MAX],
}

impl GicV3 {
    pub fn init(gicd_base: PAddr, gicr_base: PAddr) -> Self {
        let mut gic = Self {
            gicd: paddr2vaddr(gicd_base),
            gicr: paddr2vaddr(gicr_base),
            bsp_affinity: Affinity::current(),
            cpu_targets: [CpuTarget::NONE; NUM_CPUS_MAX],
        };

        // Enable affinity routing.
        write_u32(gic.gicd, GICD_CTLR, GICD_CTLR_ARE);
        gic.wait_for_rwp();

        // Enable the distributor.
        write_u32(gic.gicd, GICD_CTLR, GICD_CTLR_ARE | GICD_CTLR_ENABLE_GRP1);

        gic.init_cpu(CpuId::BSP);
        gic
    }

    /// Waits for the distributor to finish processing register writes.
    fn wait_for_rwp(&self) {
        while read_u32(self.gicd, GICD_CTLR) & GICD_CTLR_RWP != 0 {
            spin_loop();
        }
    }

    /// Finds the redistributor of the current CPU.
    fn find_redistributor(&self) -> Option<VAddr> {
        let affinity = Affinity::current();

        // Check redistributors one by one.
        let mut gicr = self.gicr;
        loop {
            // Is this redistributor for the current CPU?
            let typer = read_u64(gicr, GICR_TYPER);
            if affinity == Affinity::from_gicr_typer(typer) {
                return Some(gicr);
            }

            if typer & GICR_TYPER_LAST != 0 {
                // No more redistributors.
                return None;
            }

            let gicr_size = if typer & GICR_TYPER_VLPIS != 0 {
                // GICv4 has two more frames.
                4 * GICR_FRAME_SIZE
            } else {
                2 * GICR_FRAME_SIZE
            };

            // Move to the next redistributor.
            gicr = VAddr::new(gicr.as_usize() + gicr_size);
        }
    }
}

impl Gic for GicV3 {
    fn init_cpu(&mut self, cpu_id: CpuId) {
        let Some(gicr) = self.find_redistributor() else {
            warn!("GIC redistributor not found for CPU #{}", cpu_id.as_usize());
            return;
        };

        // Wake up the redistributor.
        let old = read_u32(gicr, GICR_WAKER);
        write_u32(gicr, GICR_WAKER, old & !GICR_WAKER_PROCESSOR_SLEEP);

        // Wait for the redistributor to wake up.
        while read_u32(gicr, GICR_WAKER) & GICR_WAKER_CHILDREN_ASLEEP != 0 {
            spin_loop();
        }

        // Use system registers.
        write_icc_sre(read_icc_sre() | ICC_SRE_SRE);
        // Set the interrupt priority mask (accept all priorities).
        write_icc_pmr(0xff);
        // Make our end_of_interrupt() work (EOImode = 0).
        write_icc_ctlr(0);
        // Enable the group 1 (non-secure mode) interrupts.
        write_icc_igrpen1(1);

        self.cpu_targets[cpu_id.as_usize()] = CpuTarget::new(Affinity::current());

        // Enable inter-processor interrupts.
        self.enable(IPI_INTID, TriggerMode::Edge);
    }

    fn enable(&self, intid: IntId, trigger: TriggerMode) {
        let irq = intid.as_u32() as usize;
        let base = if irq >= SPI_BASE {
            // SPIs need a target CPU. Route them to CPU 0.
            write_u64(
                self.gicd,
                GICD_IROUTER + irq * 8,
                self.bsp_affinity.as_u64(),
            );

            self.gicd
        } else {
            let Some(gicr) = self.find_redistributor() else {
                warn!(
                    "GIC redistributor not found, ignoring interrupt {:?}",
                    intid
                );
                return;
            };

            VAddr::new(gicr.as_usize() + GICR_FRAME_SIZE)
        };

        // IGROUPR and ISENABLER have 1 bit per interrupt.
        let pos = intid.field_pos(1);
        let bit = 1 << pos.shift;

        // Route the interrupt to group 1.
        let group = read_u32(base, IGROUPR + pos.offset);
        write_u32(base, IGROUPR + pos.offset, group | bit);

        // Set the interrupt priority.
        write_u8(base, IPRIORITYR + irq, 0x80);

        // Set the trigger mode. ICFGR has 2 bits per interrupt.
        let icfgr_pos = intid.field_pos(2);
        let icfgr = ICFGR + icfgr_pos.offset;
        let edge_bit = 0b10 << icfgr_pos.shift;
        let old = read_u32(base, icfgr);
        let new = match trigger {
            TriggerMode::Edge => old | edge_bit,
            TriggerMode::Level => old & !edge_bit,
        };
        write_u32(base, icfgr, new);

        // Enable the interrupt.
        write_u32(base, ISENABLER + pos.offset, bit);
    }

    fn acknowledge(&self) -> Option<IntId> {
        let iar = read_icc_iar1();
        let intid = IntId::new((iar & 0xff_ffff) as u32);
        if intid.as_u32() == SPURIOUS_INTID {
            return None;
        }

        if intid == IPI_INTID {
            // IPIs are only for waking up the CPU (for now). Write EOIR to
            // end the interrupt.
            self.end_of_interrupt(intid);
            return None;
        }

        Some(intid)
    }

    fn end_of_interrupt(&self, intid: IntId) {
        write_icc_eoir1(intid.as_u32() as u64);
    }

    fn send_ipi(&self, cpu_id: CpuId) {
        // Make prior stores visible to the CPU before interrupting it.
        unsafe {
            asm!("dsb ishst", options(nostack, preserves_flags));
        }

        let target = self.cpu_targets[cpu_id.as_usize()];
        write_icc_sgi1r(target.to_sgir(IPI_INTID));
    }
}

fn read_icc_sre() -> u64 {
    let value: u64;
    unsafe {
        asm!("mrs {}, icc_sre_el1", out(reg) value);
    }
    value
}

fn write_icc_sre(value: u64) {
    unsafe {
        asm!("msr icc_sre_el1, {}", "isb", in(reg) value);
    }
}

fn write_icc_pmr(value: u64) {
    unsafe {
        asm!("msr icc_pmr_el1, {}", in(reg) value);
    }
}

fn write_icc_ctlr(value: u64) {
    unsafe {
        asm!("msr icc_ctlr_el1, {}", "isb", in(reg) value);
    }
}

fn write_icc_igrpen1(value: u64) {
    unsafe {
        asm!("msr icc_igrpen1_el1, {}", "isb", in(reg) value);
    }
}

fn read_icc_iar1() -> u64 {
    let value: u64;
    unsafe {
        asm!("mrs {}, icc_iar1_el1", "dsb sy", out(reg) value);
    }
    value
}

fn write_icc_eoir1(value: u64) {
    unsafe {
        asm!("msr icc_eoir1_el1, {}", "isb", in(reg) value);
    }
}

fn write_icc_sgi1r(value: u64) {
    unsafe {
        asm!("msr icc_sgi1r_el1, {}", "isb", in(reg) value);
    }
}

// TODO: Add Mmio struct for these volatile reads/writes.
fn read_u32(base: VAddr, offset: usize) -> u32 {
    let vaddr = base.as_usize() + offset;
    unsafe { ptr::read_volatile(vaddr as *const u32) }
}

fn read_u64(base: VAddr, offset: usize) -> u64 {
    let vaddr = base.as_usize() + offset;
    unsafe { ptr::read_volatile(vaddr as *const u64) }
}

fn write_u8(base: VAddr, offset: usize, value: u8) {
    let vaddr = base.as_usize() + offset;
    unsafe { ptr::write_volatile(vaddr as *mut u8, value) }
}

fn write_u32(base: VAddr, offset: usize, value: u32) {
    let vaddr = base.as_usize() + offset;
    unsafe { ptr::write_volatile(vaddr as *mut u32, value) }
}

fn write_u64(base: VAddr, offset: usize, value: u64) {
    let vaddr = base.as_usize() + offset;
    unsafe { ptr::write_volatile(vaddr as *mut u64, value) }
}
