use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_splice(_current: &Thread) -> Result<SyscallResult, Errno> {
    // Return EINVAL (not ENOSYS) so that applications fall back to normal
    // read(2) and write(2).
    Err(Errno::EINVAL)
}
