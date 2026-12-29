use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::sys::fcntl::POSIX_FADV_DONTNEED;
use crate::types::sys::fcntl::POSIX_FADV_NOREUSE;
use crate::types::sys::fcntl::POSIX_FADV_NORMAL;
use crate::types::sys::fcntl::POSIX_FADV_RANDOM;
use crate::types::sys::fcntl::POSIX_FADV_SEQUENTIAL;
use crate::types::sys::fcntl::POSIX_FADV_WILLNEED;

pub fn sys_fadvise64(
    current: &Thread,
    fd: c_int,
    offset: off_t,
    len: off_t,
    advice: c_int,
) -> Result<SyscallResult, Errno> {
    // Check if the file descriptor is valid.
    current.process().fd_table().lock().get(fd)?;

    if offset < 0 || len < 0 {
        return Err(Errno::EINVAL);
    }

    match advice {
        POSIX_FADV_NORMAL
        | POSIX_FADV_RANDOM
        | POSIX_FADV_SEQUENTIAL
        | POSIX_FADV_WILLNEED
        | POSIX_FADV_DONTNEED
        | POSIX_FADV_NOREUSE => {
            // This is just a hint. We don't use it.
            Ok(SyscallResult::Done(0))
        }
        _ => Err(Errno::EINVAL),
    }
}
