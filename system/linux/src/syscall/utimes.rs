use super::SyscallResult;
use super::futimesat::sys_futimesat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::types::sys::time::TimeVal;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub fn sys_utimes(
    current: &Thread,
    path: UserCStr,
    times: UserPtr<[TimeVal; 2]>,
) -> Result<SyscallResult, Errno> {
    sys_futimesat(current, AT_FDCWD, path, times)
}
