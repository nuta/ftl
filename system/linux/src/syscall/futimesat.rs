use ftl::time::WallTime;
use ftl::time::WallTimeExt;

use super::SyscallResult;
use super::utimensat::update_times;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::time::TimeVal;
use crate::user::UserCStr;
use crate::user::UserPtr;

fn to_wall_time(time: TimeVal) -> Result<WallTime, Errno> {
    let since_epoch = time.to_duration().ok_or(Errno::EINVAL)?;
    Ok(WallTime::from_unix_epoch(since_epoch))
}

pub fn sys_futimesat(
    current: &Thread,
    dirfd: c_int,
    path: UserCStr,
    times: UserPtr<[TimeVal; 2]>,
) -> Result<SyscallResult, Errno> {
    let (atime, mtime) = if times.is_null() {
        let now = WallTime::now();
        (now, now)
    } else {
        let [atime, mtime] = times.read()?;
        (to_wall_time(atime)?, to_wall_time(mtime)?)
    };

    update_times(current, dirfd, path, Some(atime), Some(mtime), 0)
}
