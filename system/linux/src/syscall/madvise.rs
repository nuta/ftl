use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

const MADV_NORMAL: c_int = 0;
const MADV_RANDOM: c_int = 1;
const MADV_SEQUENTIAL: c_int = 2;
const MADV_WILLNEED: c_int = 3;
const MADV_DONTNEED: c_int = 4;
const MADV_HUGEPAGE: c_int = 14;
const MADV_NOHUGEPAGE: c_int = 15;

pub fn sys_madvise(
    current: &Thread,
    addr: usize,
    len: usize,
    advice: c_int,
) -> Result<SyscallResult, Errno> {
    match advice {
        MADV_DONTNEED => {
            current.vm().discard(addr, len)?;
            Ok(SyscallResult::Done(0))
        }
        MADV_NORMAL | MADV_RANDOM | MADV_SEQUENTIAL | MADV_WILLNEED | MADV_HUGEPAGE
        | MADV_NOHUGEPAGE => {
            // Just hints. Ignore them.
            Ok(SyscallResult::Done(0))
        }
        _ => Err(Errno::EINVAL),
    }
}
