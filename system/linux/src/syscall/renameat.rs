use super::SyscallResult;
use super::renameat2::sys_renameat2;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserCStr;

pub fn sys_renameat(
    current: &Thread,
    old_dirfd: c_int,
    old_path: UserCStr,
    new_dirfd: c_int,
    new_path: UserCStr,
) -> Result<SyscallResult, Errno> {
    sys_renameat2(current, old_dirfd, old_path, new_dirfd, new_path, 0)
}
