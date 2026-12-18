use ftl::warn;
use ftl_types::thread::ExitReason;

use super::SyscallResult;
use crate::arch::SyscallFrame;
use crate::arch::UserContext;
use crate::process::ExitStatus;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_rt_sigreturn(current: &Thread, frame: &SyscallFrame) -> Result<SyscallResult, Errno> {
    let Ok((ctx, sigmask)) = UserContext::return_from_signal(frame.sp()) else {
        let process = current.process();
        warn!(
            "pid {} is killed by SEGV while returning from signal",
            process.id().as_int()
        );

        if let Err(errno) = process.exit(ExitStatus::Code(1)) {
            warn!("failed to exit the process: {:?}", errno);
        }

        return Ok(SyscallResult::Exit(ExitReason::Errored));
    };

    current.set_signal_mask(sigmask);
    Ok(SyscallResult::Restore(ctx))
}
