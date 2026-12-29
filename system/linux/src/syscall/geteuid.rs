use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;

pub fn sys_geteuid(current: &Thread) -> Result<SyscallResult, Errno> {
    let uid = current.process().credentials().uid.effective;
    Ok(SyscallResult::Done(uid.as_u32() as c_long))
}
