use super::SyscallResult;
use super::newfstatat::sys_newfstatat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::types::sys::fcntl::AT_SYMLINK_NOFOLLOW;
use crate::types::sys::stat::Stat;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub fn sys_lstat(
    current: &Thread,
    path: UserCStr,
    buf: UserPtr<Stat>,
) -> Result<SyscallResult, Errno> {
    sys_newfstatat(current, AT_FDCWD, path, buf, AT_SYMLINK_NOFOLLOW)
}
