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
    let gid = current.process().credentials().gid.as_u32();
    real.write(&gid)?;
    effective.write(&gid)?;
    saved.write(&gid)?;
    Ok(SyscallResult::Done(0))
}
