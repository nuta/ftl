use ftl_types::thread::ExitReason;

use super::SyscallResult;
use super::try_deliver_pending_signal;
use crate::arch::SyscallFrame;
use crate::arch::UserContext;
use crate::signal::SignalSet;
use crate::thread::Interrupt;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserPtr;
use crate::wait_queue::WaitSet;

pub fn sys_rt_sigsuspend(
    current: &Thread,
    frame: &mut SyscallFrame,
    set: UserPtr<u64>,
    sigset_size: usize,
) -> Result<SyscallResult, Errno> {
    if sigset_size != size_of::<u64>() {
        return Err(Errno::EINVAL);
    }

    let raw = set.read()?;
    let process = current.process();
    let mut wait = WaitSet::new(current);
    wait.subscribe(process.signal_wait_queue());

    current.set_temporary_signal_mask(SignalSet::from_raw(raw));

    // rt_sigsuspend always fails with EINTR. This value will be restored
    // by rt_sigreturn.
    frame.set_retval(-(Errno::EINTR.as_int() as isize));

    // Wait for a signal to be delivered.
    loop {
        match current.check_interrupt() {
            None => {}
            Some(Interrupt::Exit) => {
                return Ok(SyscallResult::Exit(ExitReason::Success));
            }
            Some(Interrupt::Signal) => {
                let ctx = UserContext::from_syscall_frame(frame);
                if let Some(result) = try_deliver_pending_signal(current, ctx) {
                    // Return to the signal handler in the userspace.
                    return Ok(result);
                }
            }
        }

        if let Err(error) = wait.wait() {
            current.revert_temporary_signal_mask();
            return Err(error.into());
        }
    }
}
