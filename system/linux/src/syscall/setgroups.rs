use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setgroups(_current: &Thread) -> Result<SyscallResult, Errno> {
    // TODO: We don't support supplementary groups.
    Ok(SyscallResult::Done(0))
}
