use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

pub fn sys_fchdir(current: &Thread, fd: c_int) -> Result<SyscallResult, Errno> {
    current.process().fchdir(fd)?;
    Ok(SyscallResult::Done(0))
}
