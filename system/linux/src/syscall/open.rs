use super::SyscallResult;
use super::openat::sys_openat;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_open(
    current: &Thread,
    path: UserCStr,
    flags: c_int,
    mode: u32,
) -> Result<SyscallResult, Errno> {
    sys_openat(current, AT_FDCWD, path, flags, mode)
}
