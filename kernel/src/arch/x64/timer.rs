//! Programmable Interval Timer (PIT), aka i8254.
//!
//! <https://wiki.osdev.org/Programmable_Interval_Timer>
use core::arch::asm;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering;

use ftl_types::time::Duration;
use ftl_types::time::MonoTime;
use ftl_types::time::WallTime;

use super::ioport::in8;
use super::ioport::out8;
use super::kvmclock;
use super::rtc;

pub(super) const TIMER_IRQ: u8 = 0;

const PIT_CH0_DATA: u16 = 0x40;
const PIT_COMMAND: u16 = 0x43;

/// > Bit 7 indicates the state of the PIT channel's output pin
/// > <https://wiki.osdev.org/Programmable_Interval_Timer#:~:text=below).-,Read%20Back%20Status%20Byte,-After>
const PIT_STATUS_OUTPUT: u8 = 1 << 7;

// A well-known fixed frequency.
const PIT_HZ: u64 = 1_193_182;

const CALIBRATION_DURATION: Duration = Duration::from_millis(10);

static TSC_HZ: AtomicU64 = AtomicU64::new(0);
static UNIX_TIME_BASE_NS: AtomicU64 = AtomicU64::new(0);

pub(super) fn read_tsc() -> u64 {
    let low: u32;
    let high: u32;
    unsafe {
        asm!(
            "rdtscp",
            out("eax") low,
            out("edx") high,
            out("ecx") _,
        );
    }
    ((high as u64) << 32) | (low as u64)
}

fn measure_tsc_frequency() {
    let calibration_ticks = (PIT_HZ * CALIBRATION_DURATION.as_nanos() / 1_000_000_000) as u16;

    // Configure PIT in oneshot mode.
    unsafe {
        out8(PIT_COMMAND, 0x30); // oneshot mode
        out8(PIT_CH0_DATA, calibration_ticks as u8);
        out8(PIT_CH0_DATA, (calibration_ticks >> 8) as u8);
    }

    // Wait for the timer to complete...
    let start = read_tsc();
    loop {
        unsafe {
            out8(PIT_COMMAND, 0xe2); // read back the status
            if in8(PIT_CH0_DATA) & PIT_STATUS_OUTPUT != 0 {
                break;
            }
        }

        core::hint::spin_loop();
    }
    let end = read_tsc();

    let elapsed = end - start;
    let tsc_hz = elapsed * PIT_HZ / calibration_ticks as u64;
    TSC_HZ.store(tsc_hz, Ordering::Relaxed);
}

pub(super) fn handle_interrupt(now: MonoTime) {
    // Do timekeeping job.
    crate::timer::handle_interrupt(now);

    // Acknowledge the interrupt.
    super::get_cpuvar().arch.local_apic.acknowledge_irq();
}

pub fn timer_set(deadline: MonoTime) {
    super::get_cpuvar().arch.local_apic.set_timer(deadline);
}

pub fn monotime_read() -> MonoTime {
    let nanos = if kvmclock::is_enabled() {
        kvmclock::system_time_read()
    } else {
        let hz = TSC_HZ.load(Ordering::Relaxed);
        (read_tsc() as u128 * 1_000_000_000 / hz as u128) as u64
    };

    MonoTime::from_nanos(nanos)
}

pub fn walltime_read() -> WallTime {
    let base = UNIX_TIME_BASE_NS.load(Ordering::Relaxed);
    let uptime = monotime_read().as_duration().as_nanos();
    WallTime::from_nanos(uptime.wrapping_add(base))
}

fn read_wall_clock() {
    let now = if kvmclock::is_enabled() {
        kvmclock::walltime_read()
    } else {
        rtc::read().expect("invalid CMOS RTC date")
    };

    let since_epoch = now.since_unix_epoch();
    let uptime = monotime_read().as_duration().as_nanos();
    let offset = since_epoch.as_nanos().wrapping_sub(uptime);
    UNIX_TIME_BASE_NS.store(offset, Ordering::Relaxed);
}

pub(super) fn init() {
    if !kvmclock::init() {
        measure_tsc_frequency();
    }

    read_wall_clock();
}
