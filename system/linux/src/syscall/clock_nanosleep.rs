use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::time::WallTime;
use ftl::time::WallTimeExt;
use ftl::trace;
use ftl::warn;
use ftl_types::time::Duration;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::time::CLOCK_MONOTONIC;
use crate::types::sys::time::CLOCK_REALTIME;
use crate::types::sys::time::TIMER_ABSTIME;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;
use crate::wait_queue::WaitSet;

const SUPPORTED_FLAGS: c_int = TIMER_ABSTIME;

pub fn sys_clock_nanosleep(
    current: &Thread,
    clockid: c_int,
    flags: c_int,
    t: UserPtr<TimeSpec>,
    remain: UserPtr<TimeSpec>,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    let ts = t.read()?;
    let timeout = ts.to_duration().ok_or(Errno::EINVAL)?;
    let absolute_time = flags & TIMER_ABSTIME != 0;
    let now_mono = MonoTime::now();
    let deadline = match clockid {
        CLOCK_MONOTONIC => {
            let since_origin = if absolute_time {
                timeout
            } else {
                now_mono.as_duration().saturating_add(timeout)
            };

            MonoTime::from_duration(since_origin)
        }
        CLOCK_REALTIME => {
            let now_wall = WallTime::now().since_unix_epoch();
            let since_epoch = if absolute_time {
                timeout
            } else {
                now_wall.saturating_add(timeout)
            };

            now_mono + since_epoch.saturating_sub(now_wall)
        }
        _ => {
            warn!("clock_nanosleep: unsupported clockid: {}", clockid);
            return Err(Errno::EINVAL);
        }
    };

    let process = current.process();
    let mut wait = WaitSet::new(current);
    wait.subscribe(process.signal_wait_queue());
    loop {
        if current.is_interrupted() {
            if !absolute_time && !remain.is_null() {
                // The sleep has been interrupted by a signal. Write the
                // remaining time.
                let now = MonoTime::now();
                let duration = match deadline.duration_since(now) {
                    Some(duration) => duration,
                    None => {
                        trace!("clock_nanosleep: deadline is in the past");
                        Duration::ZERO
                    }
                };

                remain.write(&TimeSpec::from_duration(duration))?;
            }

            return Err(Errno::EINTR);
        }

        if wait.wait_until(deadline)? {
            return Ok(SyscallResult::Done(0));
        }
    }
}
