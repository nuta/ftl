use super::SyscallResult;
use crate::credentials::GId;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setgid(current: &Thread, gid: u32) -> Result<SyscallResult, Errno> {
    let gid = GId::from_raw(gid)?;
    current
        .process()
        .update_credentials(|credentials| credentials.setgid(gid))?;
    Ok(SyscallResult::Done(0))
}
