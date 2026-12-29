use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_getresuid(
    current: &Thread,
    real: UserPtr<u32>,
    effective: UserPtr<u32>,
    saved: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    let uid = current.process().credentials().uid;
    real.write(&uid.real.as_u32())?;
    effective.write(&uid.effective.as_u32())?;
    saved.write(&uid.saved.as_u32())?;
    Ok(SyscallResult::Done(0))
}
