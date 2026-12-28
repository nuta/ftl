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
    let uid = current.process().credentials().uid.as_u32();
    real.write(&uid)?;
    effective.write(&uid)?;
    saved.write(&uid)?;
    Ok(SyscallResult::Done(0))
}
