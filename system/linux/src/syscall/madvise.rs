use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

const MADV_DONTNEED: c_int = 4;

pub fn sys_madvise(
    _current: &Thread,
    _addr: usize,
    _len: usize,
    advice: c_int,
) -> Result<SyscallResult, Errno> {
    // TODO: Implement properly.
    match advice {
        MADV_DONTNEED => {
            // FIXME: This is used by V8.
            Ok(SyscallResult::Done(0))
        }
        _ => Err(Errno::EINVAL),
    }
}
