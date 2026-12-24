use super::SyscallResult;
use super::symlinkat::sys_symlinkat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_symlink(
    current: &Thread,
    target: UserCStr,
    path: UserCStr,
) -> Result<SyscallResult, Errno> {
    sys_symlinkat(current, target, AT_FDCWD, path)
}
