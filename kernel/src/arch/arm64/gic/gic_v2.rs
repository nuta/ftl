//! Generic Interrupt Controller v2 (GICv2).
//!
//! <https://developer.arm.com/documentation/ihi0048/latest/>
use core::arch::asm;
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

const GICD_CTLR: usize = 0x000;
const GICD_ISENABLER: usize = 0x100;
const GICD_IPRIORITYR: usize = 0x400;
const GICD_ITARGETSR: usize = 0x800;
const GICD_ICFGR: usize = 0xc00;
const GICD_SGIR: usize = 0xf00;
const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;

/// The IPI destination. A bitmask with only the bit for that CPU set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTarget(u8);

impl CpuTarget {
    const NONE: Self = Self(0);

    const fn new(value: u8) -> Self {
        Self(value as u8)
    }

    const fn to_sgir(self, intid: IntId) -> u32 {
        let target_list = (self.0 as u32) << 16;
        target_list | intid.as_u32()
    }
}

/// GICv2 device driver.
pub(super) struct GicV2 {
    gicd: VAddr,
    gicc: VAddr,
    /// Indexed by CPU ID.
    cpu_targets: [CpuTarget; NUM_CPUS_MAX],
}

impl GicV2 {
    pub fn init(gicd_base: PAddr, gicc_base: PAddr) -> Self {
        let mut gic = Self {
            gicd: paddr2vaddr(gicd_base),
            gicc: paddr2vaddr(gicc_base),
            cpu_targets: [CpuTarget::NONE; NUM_CPUS_MAX],
        };

        // Enable the distributor.
        gic.write_gicd(GICD_CTLR, 1);

        gic.init_cpu(CpuId::BSP);
        gic
    }

    fn read_gicc(&self, offset: usize) -> u32 {
        let vaddr = self.gicc.as_usize() + offset;
        unsafe { ptr::read_volatile(vaddr as *const u32) }
    }

    fn write_gicc(&self, offset: usize, value: u32) {
        let vaddr = self.gicc.as_usize() + offset;
        unsafe { ptr::write_volatile(vaddr as *mut u32, value) }
    }

    fn read_gicd(&self, offset: usize) -> u32 {
        let vaddr = self.gicd.as_usize() + offset;
        unsafe { ptr::read_volatile(vaddr as *const u32) }
    }

    fn write_gicd(&self, offset: usize, value: u32) {
        let vaddr = self.gicd.as_usize() + offset;
        unsafe { ptr::write_volatile(vaddr as *mut u32, value) }
    }

    fn write_gicd_byte(&self, offset: usize, value: u8) {
        let vaddr = self.gicd.as_usize() + offset;
        unsafe { ptr::write_volatile(vaddr as *mut u8, value) }
    }
}

impl Gic for GicV2 {
    fn init_cpu(&mut self, cpu_id: CpuId) {
        // Get the target for INTID 0 (IPI).
        let target_mask = (self.read_gicd(GICD_ITARGETSR) & 0xff) as u8;
        let target = CpuTarget::new(target_mask);
        self.cpu_targets[cpu_id.as_usize()] = target;

        // Set the interrupt priority mask (accept all priorities).
        self.write_gicc(GICC_PMR, 0xff);
        // Enable the CPU interface.
        self.write_gicc(GICC_CTLR, 1);

        self.enable(IPI_INTID, TriggerMode::Edge);
    }

    fn enable(&self, intid: IntId, trigger: TriggerMode) {
        let irq = intid.as_u32() as usize;

        // Set the interrupt priority.
        self.write_gicd_byte(GICD_IPRIORITYR + irq, 0x80);

        // SPIs need a target CPU. Route them to CPU 0.
        if irq >= SPI_BASE {
            self.write_gicd_byte(GICD_ITARGETSR + irq, 1);
        }

        // Set the trigger mode. ICFGR has 2 bits per interrupt.
        let icfgr_pos = intid.field_pos(2);
        let icfgr = GICD_ICFGR + icfgr_pos.offset;
        let edge_bit = 0b10 << icfgr_pos.shift;
        let old = self.read_gicd(icfgr);
        let new = match trigger {
            TriggerMode::Edge => old | edge_bit,
            TriggerMode::Level => old & !edge_bit,
        };
        self.write_gicd(icfgr, new);

        // Enable the interrupt. ISENABLER has 1 bit per interrupt.
        let pos = intid.field_pos(1);
        self.write_gicd(GICD_ISENABLER + pos.offset, 1 << pos.shift);
    }

    fn acknowledge(&self) -> Option<IntId> {
        let iar = self.read_gicc(GICC_IAR);
        let intid = iar & 0x3ff;
        if intid == SPURIOUS_INTID {
            return None;
        }

        if intid == IPI_INTID.as_u32() {
            // IPIs are only for waking up the CPU (for now). Write EOIR to
            // end the interrupt.
            self.write_gicc(GICC_EOIR, iar);
            return None;
        }

        Some(IntId::new(intid))
    }

    fn end_of_interrupt(&self, intid: IntId) {
        self.write_gicc(GICC_EOIR, intid.as_u32());
    }

    fn send_ipi(&self, cpu_id: CpuId) {
        // Make prior stores visible to the CPU before interrupting it.
        unsafe {
            asm!("dsb ishst", options(nostack, preserves_flags));
        }

        let target = self.cpu_targets[cpu_id.as_usize()];
        self.write_gicd(GICD_SGIR, target.to_sgir(IPI_INTID));
    }
}
