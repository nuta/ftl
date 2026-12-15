use super::SyscallResult;
use super::mkdirat::sys_mkdirat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_mkdir(current: &Thread, path: UserCStr, mode: u32) -> Result<SyscallResult, Errno> {
    sys_mkdirat(current, AT_FDCWD, path, mode)
}
