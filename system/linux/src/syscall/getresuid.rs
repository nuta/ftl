use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_getresuid(
    _current: &Thread,
    real: UserPtr<u32>,
    effective: UserPtr<u32>,
    saved: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    // We don't implement the concept of user/group. Everything runs as root.
    real.write(&0)?;
    effective.write(&0)?;
    saved.write(&0)?;
    Ok(SyscallResult::Done(0))
}
