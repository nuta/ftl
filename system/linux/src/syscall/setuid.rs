use super::SyscallResult;
use crate::credentials::UId;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setuid(current: &Thread, uid: u32) -> Result<SyscallResult, Errno> {
    let uid = UId::from_raw(uid)?;
    current
        .process()
        .update_credentials(|credentials| credentials.setuid(uid))?;
    Ok(SyscallResult::Done(0))
}
