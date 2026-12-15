use super::SyscallResult;
use crate::signal::SigAction;
use crate::signal::Signal;
use crate::thread::Thread;
use crate::types;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_rt_sigaction(
    current: &Thread,
    signal: c_int,
    action: UserPtr<types::signal::SigAction>,
    old_action: UserPtr<types::signal::SigAction>,
    sigset_size: usize,
) -> Result<SyscallResult, Errno> {
    if sigset_size != size_of::<u64>() {
        return Err(Errno::EINVAL);
    }

    let signal = Signal::from_raw(signal)?;
    if signal.is_uncatchable() {
        return Err(Errno::EINVAL);
    }

    let new_action = if action.is_null() {
        None
    } else {
        let raw = action.read()?;
        Some(SigAction::from_raw(raw))
    };

    let old = current.process().sigaction(signal, new_action);
    if !old_action.is_null() {
        old_action.write(&old.to_raw())?;
    }

    Ok(SyscallResult::Done(0))
}
