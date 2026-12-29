//! ARM Generic Timer (virtual timer), and PL031 RTC for the wall clock.
use core::arch::asm;
use core::ptr;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering;

use ftl_types::time::MonoTime;
use ftl_types::time::WallTime;
use ftl_utils::spinlock::SpinLock;

use super::gic;
use super::gic::IntId;
use super::gic::TriggerMode;
use super::paddr2vaddr;
use crate::address::PAddr;

pub(super) static TIMER: SpinLock<Option<GenericTimer>> = SpinLock::new(None);

/// ARM Generic Timer (virtual timer).
pub(super) struct GenericTimer {
    intid: IntId,
}

impl GenericTimer {
    fn init(intid: IntId) -> Self {
        gic::enable(intid, TriggerMode::Level);
        Self { intid }
    }

    pub fn intid(&self) -> IntId {
        self.intid
    }
}

const NANOS_PER_SEC: u64 = 1_000_000_000;

static UNIX_TIME_BASE_NS: AtomicU64 = AtomicU64::new(0);

/// Reads the counter frequency (CNTFRQ_EL0).
fn read_counter_hz() -> u64 {
    let hz: u64;
    unsafe {
        asm!("mrs {}, cntfrq_el0", out(reg) hz);
    }
    hz
}

/// Reads the virtual counter (CNTVCT_EL0).
fn read_counter() -> u64 {
    let count: u64;
    unsafe {
        asm!(
            "isb", // Prevent speculative reads.
            "mrs {}, cntvct_el0",
            out(reg) count,
        );
    }
    count
}

/// Writes the compare value (CNTV_CVAL_EL0).
fn write_compare_value(value: u64) {
    unsafe {
        asm!("msr cntv_cval_el0, {}", in(reg) value);
    }
}

// Updates the timer control register (CNTV_CTL_EL0).
fn write_control(value: u64) {
    unsafe {
        asm!("msr cntv_ctl_el0, {}", "isb", in(reg) value);
    }
}

pub fn timer_set(deadline: MonoTime) {
    let hz = read_counter_hz() as u128;

    // Round up so that when an interrupt is fired, the deadline has been
    // reached.
    let ticks = (deadline.as_duration().as_nanos() as u128 * hz).div_ceil(NANOS_PER_SEC as u128);

    // Fires the interrupt when the counter reaches the deadline. If it's in
    // the past, the interrupt fires immediately.
    write_compare_value(ticks as u64);

    // Enable the timer.
    write_control(1 << 0); // ENABLE bit
}

pub fn monotime_read() -> MonoTime {
    let hz = read_counter_hz();
    let nanos = (read_counter() as u128 * NANOS_PER_SEC as u128 / hz as u128) as u64;
    MonoTime::from_nanos(nanos)
}

pub fn walltime_read() -> WallTime {
    let base = UNIX_TIME_BASE_NS.load(Ordering::Relaxed);
    let uptime = monotime_read().as_duration().as_nanos();
    WallTime::from_nanos(uptime.wrapping_add(base))
}

pub(super) fn handle_interrupt(now: MonoTime) {
    // The timer interrupt is level-triggered. Disable the timer until we set a
    // new deadline.
    write_control(0);

    crate::timer::handle_interrupt(now);
}

/// Reads the wall clock from PL031 RTC.
fn read_wall_clock(rtc_base: PAddr) {
    // RTCDR: the current UNIX time in seconds.
    let vaddr = paddr2vaddr(rtc_base).as_usize();
    let secs = unsafe { ptr::read_volatile(vaddr as *const u32) } as u64;

    let offset = (secs * NANOS_PER_SEC).wrapping_sub(monotime_read().as_duration().as_nanos());
    UNIX_TIME_BASE_NS.store(offset, Ordering::Relaxed);
}

pub(super) fn init(intid: IntId, rtc_base: Option<PAddr>) {
    match rtc_base {
        Some(rtc_base) => read_wall_clock(rtc_base),
        None => warn!("RTC not found, the wall clock starts at the UNIX epoch"),
    }

    let timer = GenericTimer::init(intid);
    *TIMER.lock() = Some(timer);
}

pub(super) fn init_secondary() {
    if let Some(timer) = TIMER.lock().as_ref() {
        gic::enable(timer.intid(), TriggerMode::Level);
    }
}
