//! Generic Interrupt Controller v2 (GICv2).
//!
//! <https://developer.arm.com/documentation/ihi0048/latest/>
use core::ptr;

use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use super::paddr2vaddr;
use crate::address::PAddr;
use crate::address::VAddr;

const GICD_CTLR: usize = 0x000;
const GICD_ISENABLER: usize = 0x100;
const GICD_IPRIORITYR: usize = 0x400;
const GICD_ITARGETSR: usize = 0x800;
const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;

/// The first Shared Peripheral Interrupt (SPI). Interrupts below this are
/// per-CPU (SGIs and PPIs).
const SPI_BASE: usize = 32;

/// The interrupt ID of a spurious read: no interrupt is pending.
const SPURIOUS_INTID: u32 = 1023;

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

pub(super) static GIC: SpinLock<Option<Gic>> = SpinLock::new(None);

/// GICv2 device driver.
pub(super) struct Gic {
    gicd: VAddr,
    gicc: VAddr,
}

impl Gic {
    fn init(gicd_base: PAddr, gicc_base: PAddr) -> Self {
        let gic = Self {
            gicd: paddr2vaddr(gicd_base),
            gicc: paddr2vaddr(gicc_base),
        };

        // Set the interrupt priority mask (accept all priorities).
        gic.write_gicc(GICC_PMR, 0xff);
        // Enable the CPU interface.
        gic.write_gicc(GICC_CTLR, 1);
        // Enable the distributor.
        gic.write_gicd(GICD_CTLR, 1);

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
        let intid = self.read_gicc(GICC_IAR) & 0x3ff;
        if intid == SPURIOUS_INTID {
            return None;
        }

        Some(IntId::new(intid))
    }

    /// Tells the GIC that the interrupt has been handled.
    pub fn end_of_interrupt(&self, intid: IntId) {
        self.write_gicc(GICC_EOIR, intid.as_u32());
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
