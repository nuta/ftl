use super::SyscallResult;
use super::fchmodat::sys_fchmodat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_chmod(current: &Thread, path: UserCStr, mode: u32) -> Result<SyscallResult, Errno> {
    sys_fchmodat(current, AT_FDCWD, path, mode)
}
