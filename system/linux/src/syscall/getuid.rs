use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;

pub fn sys_getuid(current: &Thread) -> Result<SyscallResult, Errno> {
    let uid = current.process().credentials().uid.real;
    Ok(SyscallResult::Done(uid.as_u32() as c_long))
}
