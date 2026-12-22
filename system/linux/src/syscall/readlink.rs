use super::SyscallResult;
use super::readlinkat::sys_readlinkat;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_readlink(
    current: &Thread,
    path: UserCStr,
    buf: usize,
    bufsiz: size_t,
) -> Result<SyscallResult, Errno> {
    sys_readlinkat(current, AT_FDCWD, path, buf, bufsiz)
}
