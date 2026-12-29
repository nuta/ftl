use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;

pub fn sys_getgid(current: &Thread) -> Result<SyscallResult, Errno> {
    let gid = current.process().credentials().gid.real;
    Ok(SyscallResult::Done(gid.as_u32() as c_long))
}
