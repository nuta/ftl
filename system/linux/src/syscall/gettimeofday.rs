use ftl::time::WallTime;
use ftl::time::WallTimeExt;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::time::TimeVal;
use crate::types::sys::time::TimeZone;
use crate::user::UserPtr;

pub fn sys_gettimeofday(
    _current: &Thread,
    tv: UserPtr<TimeVal>,
    tz: UserPtr<TimeZone>,
) -> Result<SyscallResult, Errno> {
    if !tv.is_null() {
        let since_epoch = WallTime::now().since_unix_epoch();
        tv.write(&TimeVal::from_duration(since_epoch))?;
    }

    if !tz.is_null() {
        tz.write(&TimeZone::UTC)?;
    }

    Ok(SyscallResult::Done(0))
}
