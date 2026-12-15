use super::SyscallResult;
use super::renameat2::sys_renameat2;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_rename(
    current: &Thread,
    old_path: UserCStr,
    new_path: UserCStr,
) -> Result<SyscallResult, Errno> {
    sys_renameat2(current, AT_FDCWD, old_path, AT_FDCWD, new_path, 0)
}
