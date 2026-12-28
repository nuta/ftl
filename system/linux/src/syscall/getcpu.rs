use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_getcpu(
    _current: &Thread,
    cpu: UserPtr<u32>,
    node: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    // TODO: Support multiple CPUs.
    if !cpu.is_null() {
        cpu.write(&0)?;
    }

    if !node.is_null() {
        node.write(&0)?;
    }

    Ok(SyscallResult::Done(0))
}
