use super::SyscallResult;
use crate::signal::SignalSet;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_rt_sigprocmask(
    current: &Thread,
    how: c_int,
    set: UserPtr<u64>,
    old_set: UserPtr<u64>,
    sigset_size: usize,
) -> Result<SyscallResult, Errno> {
    if sigset_size != size_of::<u64>() {
        return Err(Errno::EINVAL);
    }

    let new = if set.is_null() {
        None
    } else {
        let raw = set.read()?;
        Some(SignalSet::from_raw(raw))
    };

    let old = current.sigprocmask(how, new)?;
    if !old_set.is_null() {
        old_set.write(&old.to_raw())?;
    }

    Ok(SyscallResult::Done(0))
}
