use ftl::time::WallTime;
use ftl::time::WallTimeExt;

use super::SyscallResult;
use super::utimensat::update_times;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::types::sys::time::TimeSpec;
use crate::types::sys::time::time_t;
use crate::types::utime::UTimBuf;
use crate::user::UserCStr;
use crate::user::UserPtr;

fn to_wall_time(secs: time_t) -> Result<WallTime, Errno> {
    let since_epoch = TimeSpec::from_secs(secs)
        .to_duration()
        .ok_or(Errno::EINVAL)?;
    Ok(WallTime::from_unix_epoch(since_epoch))
}

pub fn sys_utime(
    current: &Thread,
    path: UserCStr,
    times: UserPtr<UTimBuf>,
) -> Result<SyscallResult, Errno> {
    let (atime, mtime) = if times.is_null() {
        let now = WallTime::now();
        (now, now)
    } else {
        let times = times.read()?;
        (to_wall_time(times.actime)?, to_wall_time(times.modtime)?)
    };

    update_times(current, AT_FDCWD, path, Some(atime), Some(mtime), 0)
}
