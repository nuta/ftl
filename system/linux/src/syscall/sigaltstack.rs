use super::SyscallResult;
use crate::arch::SyscallFrame;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::signal::StackT;
use crate::user::UserPtr;

pub fn sys_sigaltstack(
    current: &Thread,
    frame: &SyscallFrame,
    ss: UserPtr<StackT>,
    old_ss: UserPtr<StackT>,
) -> Result<SyscallResult, Errno> {
    let new = if ss.is_null() { None } else { Some(ss.read()?) };

    let old = current.sigaltstack(new, frame.sp())?;
    if !old_ss.is_null() {
        old_ss.write(&old)?;
    }

    Ok(SyscallResult::Done(0))
}
