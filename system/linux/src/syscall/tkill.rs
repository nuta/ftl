use super::SyscallResult;
use crate::process::PId;
use crate::signal::Signal;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

pub fn sys_tkill(current: &Thread, tid: c_int, signal: c_int) -> Result<SyscallResult, Errno> {
    if tid <= 0 {
        return Err(Errno::EINVAL);
    }

    let signal = if signal == 0 {
        None
    } else {
        Some(Signal::from_raw(signal)?)
    };

    // Find the process that has the target thread.
    let tid = PId::new(tid);
    let process = current
        .process()
        .global()
        .processes
        .lock()
        .get(tid)
        .ok_or(Errno::ESRCH)?;

    // Find the target thread.
    let thread = process.get_thread_by_tid(tid).ok_or(Errno::ESRCH)?;

    if let Some(signal) = signal {
        thread.try_send_signal(signal)?;
    }

    Ok(SyscallResult::Done(0))
}
