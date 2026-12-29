use core::cmp::min;

use ftl_types::time::Duration;

use crate::types::c_int;
use crate::types::c_long;
use crate::user::Pod;

pub const CLOCK_REALTIME: c_int = 0;
pub const CLOCK_MONOTONIC: c_int = 1;
pub const CLOCK_MONOTONIC_RAW: c_int = 4;
pub const CLOCK_REALTIME_COARSE: c_int = 5;
pub const CLOCK_MONOTONIC_COARSE: c_int = 6;
pub const CLOCK_BOOTTIME: c_int = 7;

pub const TIMER_ABSTIME: c_int = 1;

pub type time_t = c_long;

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct TimeSpec {
    pub tv_sec: time_t,
    pub tv_nsec: c_long,
}

unsafe impl Pod for TimeSpec {}

impl TimeSpec {
    pub fn from_secs(secs: time_t) -> Self {
        Self {
            tv_sec: secs,
            tv_nsec: 0,
        }
    }

    pub fn from_nanos(nanos: u64) -> Self {
        Self {
            tv_sec: (nanos / 1_000_000_000) as time_t,
            tv_nsec: (nanos % 1_000_000_000) as c_long,
        }
    }

    pub fn from_duration(duration: Duration) -> Self {
        Self::from_nanos(duration.as_nanos())
    }

    pub fn to_nanos(&self) -> Option<u64> {
        if self.tv_sec < 0 || self.tv_nsec < 0 || self.tv_nsec >= 1_000_000_000 {
            return None;
        }

        (self.tv_sec as u64)
            .checked_mul(1_000_000_000)?
            .checked_add(self.tv_nsec as u64)
    }

    pub fn to_millis_ceil(&self) -> Option<c_int> {
        let nanos = self.to_nanos()?;
        let millis = min(nanos.div_ceil(1_000_000), c_int::MAX as u64);
        Some(millis as c_int)
    }
}

#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct TimeVal {
    pub tv_sec: time_t,
    pub tv_usec: c_long,
}

unsafe impl Pod for TimeVal {}

impl TimeVal {
    pub fn from_nanos(nanos: u64) -> Self {
        Self {
            tv_sec: (nanos / 1_000_000_000) as time_t,
            tv_usec: (nanos % 1_000_000_000 / 1_000) as c_long,
        }
    }

    pub fn to_nanos(&self) -> Option<u64> {
        if self.tv_sec < 0 || self.tv_usec < 0 || self.tv_usec >= 1_000_000 {
            return None;
        }

        (self.tv_sec as u64)
            .checked_mul(1_000_000_000)?
            .checked_add(self.tv_usec as u64 * 1_000)
    }
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct TimeZone {
    pub tz_minuteswest: c_int,
    pub tz_dsttime: c_int,
}

unsafe impl Pod for TimeZone {}

impl TimeZone {
    pub const UTC: Self = Self {
        tz_minuteswest: 0,
        tz_dsttime: 0,
    };
}
