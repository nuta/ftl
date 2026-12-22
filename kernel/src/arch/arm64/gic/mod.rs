//! Generic Interrupt Controller (GIC).
mod gic_v2;
mod gic_v3;

use core::mem::MaybeUninit;

use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use self::gic_v2::GicV2;
use self::gic_v3::GicV3;
use crate::address::PAddr;
use crate::cpuvar::CpuId;

/// The first Shared Peripheral Interrupt (SPI). Interrupts below this are
/// per-CPU (SGIs and PPIs).
const SPI_BASE: usize = 32;

/// The interrupt ID of a spurious read: no interrupt is pending.
const SPURIOUS_INTID: u32 = 1023;

/// IPI: Inter-Processor Interrupt.
const IPI_INTID: IntId = IntId::new(0);

/// The position of an interrupt's field in an array of 32-bit registers. GIC
/// registers have some such arrays.
struct FieldPos {
    /// The register offset in bytes.
    offset: usize,
    /// The position of the field in the register.
    shift: usize,
}

/// A GIC interrupt ID (INTID).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntId(u32);

impl IntId {
    pub const fn new(intid: u32) -> Self {
        Self(intid)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }

    const fn field_pos(self, bits_per_irq: usize) -> FieldPos {
        let irq = self.0 as usize;
        let irqs_per_reg = 32 / bits_per_irq;
        FieldPos {
            offset: (irq / irqs_per_reg) * size_of::<u32>(),
            shift: (irq % irqs_per_reg) * bits_per_irq,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    Edge,
    Level,
}

/// A GIC device driver.
pub trait Gic: Send {
    /// Initializes the per-CPU registers.
    fn init_cpu(&mut self, cpu_id: CpuId);

    fn enable(&self, intid: IntId, trigger: TriggerMode);

    /// Gets the next pending interrupt.
    fn acknowledge(&self) -> Option<IntId>;

    /// Tells the GIC that the interrupt has been handled.
    fn end_of_interrupt(&self, intid: IntId);

    fn send_ipi(&self, cpu_id: CpuId);
}

pub static GIC: SpinLock<Option<&'static mut dyn Gic>> = SpinLock::new(None);

// The heap is not available yet when the GIC is initialized.
static mut GIC_V2: MaybeUninit<GicV2> = MaybeUninit::uninit();
static mut GIC_V3: MaybeUninit<GicV3> = MaybeUninit::uninit();

fn register_gic<T: Gic + 'static>(slot: *mut MaybeUninit<T>, gic: T) {
    // SAFETY: This is called only once, by BSP.
    let gic = unsafe { (*slot).write(gic) };
    *GIC.lock() = Some(gic);
}

pub fn enable(intid: IntId, trigger: TriggerMode) {
    let gic = GIC.lock();
    let Some(gic) = gic.as_ref() else {
        warn!("GIC is not initialized, ignoring interrupt {:?}", intid);
        return;
    };

    gic.enable(intid, trigger);
}

pub fn interrupt_acquire(irq: u8) -> Result<(), ErrorCode> {
    enable(IntId::new(irq as u32), TriggerMode::Level);
    Ok(())
}

pub fn init_v2(gicd_base: PAddr, gicc_base: PAddr) {
    let gic = GicV2::init(gicd_base, gicc_base);
    register_gic(&raw mut GIC_V2, gic);
}

pub fn init_v3(gicd_base: PAddr, gicr_base: PAddr) {
    let gic = GicV3::init(gicd_base, gicr_base);
    register_gic(&raw mut GIC_V3, gic);
}

pub fn init_secondary(cpu_id: CpuId) {
    if let Some(gic) = GIC.lock().as_mut() {
        gic.init_cpu(cpu_id);
    }
}
