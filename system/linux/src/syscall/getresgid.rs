use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_getresgid(
    current: &Thread,
    real: UserPtr<u32>,
    effective: UserPtr<u32>,
    saved: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    let gid = current.process().credentials().gid;
    real.write(&gid.real.as_u32())?;
    effective.write(&gid.effective.as_u32())?;
    saved.write(&gid.saved.as_u32())?;
    Ok(SyscallResult::Done(0))
}
