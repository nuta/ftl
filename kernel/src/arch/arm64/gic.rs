//! Generic Interrupt Controller v2 (GICv2).
//!
//! <https://developer.arm.com/documentation/ihi0048/latest/>
use core::arch::asm;
use core::ptr;

use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use super::NUM_CPUS_MAX;
use super::paddr2vaddr;
use crate::address::PAddr;
use crate::address::VAddr;
use crate::cpuvar::CpuId;

const GICD_CTLR: usize = 0x000;
const GICD_ISENABLER: usize = 0x100;
const GICD_IPRIORITYR: usize = 0x400;
const GICD_ITARGETSR: usize = 0x800;
const GICD_SGIR: usize = 0xf00;
const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;

/// The first Shared Peripheral Interrupt (SPI). Interrupts below this are
/// per-CPU (SGIs and PPIs).
const SPI_BASE: usize = 32;

/// The interrupt ID of a spurious read: no interrupt is pending.
const SPURIOUS_INTID: u32 = 1023;

/// IPI: Inter-Processor Interrupt.
const IPI_INTID: IntId = IntId::new(0);

/// A GIC interrupt ID (INTID).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IntId(u32);

impl IntId {
    pub const fn new(intid: u32) -> Self {
        Self(intid)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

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

pub(super) static GIC: SpinLock<Option<Gic>> = SpinLock::new(None);

/// GICv2 device driver.
pub(super) struct Gic {
    gicd: VAddr,
    gicc: VAddr,
    /// Indexed by CPU ID.
    cpu_targets: [CpuTarget; NUM_CPUS_MAX],
}

impl Gic {
    fn init(gicd_base: PAddr, gicc_base: PAddr) -> Self {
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

    /// Initializes the per-CPU registers.
    fn init_cpu(&mut self, cpu_id: CpuId) {
        // Get the target for INTID 0 (IPI).
        let target_mask = (self.read_gicd(GICD_ITARGETSR) & 0xff) as u8;
        let target = CpuTarget::new(target_mask);
        self.cpu_targets[cpu_id.as_usize()] = target;

        // Set the interrupt priority mask (accept all priorities).
        self.write_gicc(GICC_PMR, 0xff);
        // Enable the CPU interface.
        self.write_gicc(GICC_CTLR, 1);

        self.enable(IPI_INTID);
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

    fn enable(&self, intid: IntId) {
        let irq = intid.as_u32() as usize;

        // Set the interrupt priority.
        self.write_gicd_byte(GICD_IPRIORITYR + irq, 0x80);

        // SPIs need a target CPU. Route them to CPU 0.
        if irq >= SPI_BASE {
            self.write_gicd_byte(GICD_ITARGETSR + irq, 1);
        }

        // Enable the interrupt.
        let offset = GICD_ISENABLER + (irq / 32) * 4;
        self.write_gicd(offset, 1 << (irq % 32));
    }

    /// Gets the next pending interrupt.
    pub fn acknowledge(&self) -> Option<IntId> {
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

    /// Tells the GIC that the interrupt has been handled.
    pub fn end_of_interrupt(&self, intid: IntId) {
        self.write_gicc(GICC_EOIR, intid.as_u32());
    }

    pub fn send_ipi(&self, cpu_id: CpuId) {
        // Make prior stores visible to the CPU before interrupting it.
        unsafe {
            asm!("dsb ishst", options(nostack, preserves_flags));
        }

        let target = self.cpu_targets[cpu_id.as_usize()];
        self.write_gicd(GICD_SGIR, target.to_sgir(IPI_INTID));
    }
}

pub(super) fn enable(intid: IntId) {
    let gic = GIC.lock();
    let Some(gic) = gic.as_ref() else {
        warn!("GIC is not initialized, ignoring interrupt {:?}", intid);
        return;
    };

    gic.enable(intid);
}

pub fn interrupt_acquire(irq: u8) -> Result<(), ErrorCode> {
    enable(IntId::new(irq as u32));
    Ok(())
}

pub(super) fn init(gicd_base: PAddr, gicc_base: PAddr) {
    let gic = Gic::init(gicd_base, gicc_base);
    *GIC.lock() = Some(gic);
}

pub(super) fn init_secondary(cpu_id: CpuId) {
    if let Some(gic) = GIC.lock().as_mut() {
        gic.init_cpu(cpu_id);
    }
}
