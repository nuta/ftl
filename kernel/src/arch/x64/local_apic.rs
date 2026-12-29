use core::cmp::min;

use ftl_types::time::Duration;
use ftl_types::time::MonoTime;

use super::MIN_PAGE_SIZE;
use super::io_apic::IRQ_VECTOR_BASE;
use super::msr::rdmsr;
use super::paddr2vaddr;
use super::timer::TIMER_IRQ;
use super::timer::monotime_read;
use crate::address::PAddr;
use crate::address::VAddr;

const MSR_IA32_APIC_BASE: u32 = 0x1b;
pub(super) const SPURIOUS_INTERRUPT_VECTOR: u8 = 0xff;

const ICR_DELIVERY_FIXED: u32 = 0b000 << 8;
const ICR_DELIVERY_INIT: u32 = 0b101 << 8;
const ICR_DELIVERY_STARTUP: u32 = 0b110 << 8;
const ICR_DELIVERY_PENDING: u32 = 1 << 12;
const ICR_LEVEL_ASSERT: u32 = 1 << 14;

const TIMER_DIVIDE_BY_16: u32 = 0b0011;
const TIMER_MASKED: u32 = 1 << 16;
const CALIBRATION_DURATION: Duration = Duration::from_millis(10);
const MAX_TIMER_DURATION: Duration = Duration::from_secs(1);

fn read(base: VAddr, reg: Reg) -> u32 {
    let addr = (base.as_usize() + reg as usize) as *const u32;
    unsafe { core::ptr::read_volatile(addr) }
}

fn write(base: VAddr, reg: Reg, value: u32) {
    let addr = (base.as_usize() + reg as usize) as *mut u32;
    unsafe {
        core::ptr::write_volatile(addr, value);
    }
}

/// Local APIC registers.
#[repr(usize)]
enum Reg {
    TaskPriority = 0x80,
    EndOfInterrupt = 0xb0,
    SpuriousInterruptVector = 0xf0,
    InterruptCommandLow = 0x300,
    InterruptCommandHigh = 0x310,
    LvtTimer = 0x320,
    TimerInitialCount = 0x380,
    TimerCurrentCount = 0x390,
    TimerDivideConfig = 0x3e0,
}

fn measure_lapic_frequency(base: VAddr) -> u64 {
    write(base, Reg::TimerDivideConfig, TIMER_DIVIDE_BY_16);
    write(base, Reg::LvtTimer, TIMER_MASKED);
    write(base, Reg::TimerInitialCount, u32::MAX);

    let start = monotime_read();
    let elapsed = loop {
        match monotime_read().duration_since(start) {
            Some(elapsed) if elapsed >= CALIBRATION_DURATION => break elapsed,
            _ => core::hint::spin_loop(),
        }
    };

    let elapsed_ticks = (u32::MAX - read(base, Reg::TimerCurrentCount)) as u64;
    elapsed_ticks * 1_000_000_000 / elapsed.as_nanos()
}

fn init_lapic_timer(base: VAddr) -> u64 {
    let timer_hz = measure_lapic_frequency(base);
    trace!("Local APIC timer: {} Hz", timer_hz);

    write(base, Reg::TimerInitialCount, 0);
    let vector = (IRQ_VECTOR_BASE + TIMER_IRQ) as u32;
    write(base, Reg::LvtTimer, vector);
    timer_hz
}

/// The local APIC ID, which identifies a CPU in IPIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApicId(u8);

impl ApicId {
    pub const fn new(id: u8) -> Self {
        Self(id)
    }

    pub const fn as_u8(self) -> u8 {
        self.0
    }
}

/// An inter-processor interrupt (IPI).
pub enum Ipi {
    /// Resets the CPU and makes it wait for a Startup IPI.
    Init,
    /// Starts the CPU in real mode at the page.
    Startup(PAddr),
    /// Raises an interrupt with the vector.
    Fixed(u8),
}

impl Ipi {
    fn command(&self) -> u32 {
        match self {
            Ipi::Init => ICR_DELIVERY_INIT | ICR_LEVEL_ASSERT,
            Ipi::Startup(paddr) => {
                let page = (paddr.as_usize() / MIN_PAGE_SIZE) as u32;
                ICR_DELIVERY_STARTUP | ICR_LEVEL_ASSERT | page
            }
            Ipi::Fixed(vector) => ICR_DELIVERY_FIXED | ICR_LEVEL_ASSERT | *vector as u32,
        }
    }
}

pub struct LocalApic {
    base: VAddr,
    timer_hz: u64,
}

impl LocalApic {
    pub fn init() -> Self {
        let base_paddr = unsafe { rdmsr(MSR_IA32_APIC_BASE) & 0xfffff000 };
        let base = paddr2vaddr(PAddr::new(base_paddr as usize));

        // Accept all interrupts.
        write(base, Reg::TaskPriority, 0);
        // Enable APIC and route spurious interrupts.
        write(
            base,
            Reg::SpuriousInterruptVector,
            (1 << 8) | (SPURIOUS_INTERRUPT_VECTOR as u32),
        );

        let timer_hz = init_lapic_timer(base);
        Self { base, timer_hz }
    }

    pub fn set_timer(&self, deadline: MonoTime) {
        let mut duration = match deadline.duration_since(monotime_read()) {
            Some(duration) => duration,
            None => Duration::ZERO,
        };

        duration = min(duration, MAX_TIMER_DURATION);
        let mut ticks = (duration.as_nanos() * self.timer_hz).div_ceil(1_000_000_000);
        if ticks == 0 {
            ticks = 1;
        }

        write(self.base, Reg::TimerInitialCount, ticks as u32);
    }

    pub fn acknowledge_irq(&self) {
        write(self.base, Reg::EndOfInterrupt, 0);
    }

    pub fn send_ipi(&self, dest: ApicId, ipi: Ipi) {
        write(self.base, Reg::InterruptCommandHigh, (dest.0 as u32) << 24);
        write(self.base, Reg::InterruptCommandLow, ipi.command());

        while read(self.base, Reg::InterruptCommandLow) & ICR_DELIVERY_PENDING != 0 {
            core::hint::spin_loop();
        }
    }
}
