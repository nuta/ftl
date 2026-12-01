use core::cmp::min;

use ftl_types::time::Duration;
use ftl_types::time::MonoTime;

use super::io_apic::IRQ_VECTOR_BASE;
use super::msr::rdmsr;
use super::paddr2vaddr;
use super::timer::TIMER_IRQ;
use super::timer::monotime_read;
use crate::address::PAddr;
use crate::address::VAddr;

const MSR_IA32_APIC_BASE: u32 = 0x1b;
pub(super) const SPURIOUS_INTERRUPT_VECTOR: u8 = 0xff;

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
        let elapsed = monotime_read().as_nanos() - start.as_nanos();
        if elapsed >= CALIBRATION_DURATION.as_nanos() {
            break elapsed;
        }

        core::hint::spin_loop();
    };

    let elapsed_ticks = (u32::MAX - read(base, Reg::TimerCurrentCount)) as u64;
    elapsed_ticks * 1_000_000_000 / elapsed
}

fn init_lapic_timer(base: VAddr) -> u64 {
    let timer_hz = measure_lapic_frequency(base);
    trace!("Local APIC timer: {} Hz", timer_hz);

    write(base, Reg::TimerInitialCount, 0);
    let vector = (IRQ_VECTOR_BASE + TIMER_IRQ) as u32;
    write(base, Reg::LvtTimer, vector);
    timer_hz
}

pub struct LocalApic {
    base: VAddr,
    timer_hz: u64,
}

impl LocalApic {
    pub fn init() -> Self {
        let base_paddr = unsafe { rdmsr(MSR_IA32_APIC_BASE) & 0xfffff000 };
        let base = paddr2vaddr(PAddr::new(base_paddr as usize));
        trace!("Local APIC base: {:x}", base_paddr);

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
        let mut nanos = match deadline.duration_since(monotime_read()) {
            Some(duration) => duration.as_nanos(),
            None => 0,
        };

        nanos = min(nanos, MAX_TIMER_DURATION.as_nanos());
        let mut ticks = (nanos * self.timer_hz).div_ceil(1_000_000_000);
        if ticks == 0 {
            ticks = 1;
        }

        write(self.base, Reg::TimerInitialCount, ticks as u32);
    }

    pub fn acknowledge_irq(&self) {
        write(self.base, Reg::EndOfInterrupt, 0);
    }
}
