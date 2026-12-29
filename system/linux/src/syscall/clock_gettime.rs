use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::time::WallTime;
use ftl::time::WallTimeExt;
use ftl::warn;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::time::CLOCK_BOOTTIME;
use crate::types::sys::time::CLOCK_MONOTONIC;
use crate::types::sys::time::CLOCK_MONOTONIC_COARSE;
use crate::types::sys::time::CLOCK_MONOTONIC_RAW;
use crate::types::sys::time::CLOCK_REALTIME;
use crate::types::sys::time::CLOCK_REALTIME_COARSE;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;

pub fn sys_clock_gettime(
    _current: &Thread,
    clockid: c_int,
    tp: UserPtr<TimeSpec>,
) -> Result<SyscallResult, Errno> {
    let duration = match clockid {
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_RAW | CLOCK_MONOTONIC_COARSE | CLOCK_BOOTTIME => {
            MonoTime::now().as_duration()
        }
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE => WallTime::now().since_unix_epoch(),
        _ => {
            warn!("clock_gettime: unsupported clockid: {}", clockid);
            return Err(Errno::EINVAL);
        }
    };

    tp.write(&TimeSpec::from_duration(duration))?;
    Ok(SyscallResult::Done(0))
}
