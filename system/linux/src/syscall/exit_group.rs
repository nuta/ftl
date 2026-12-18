use ftl_types::thread::ExitReason;

use super::SyscallResult;
use crate::process::ExitStatus;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

pub fn sys_exit_group(current: &Thread, status: c_int) -> Result<SyscallResult, Errno> {
    let reason = match status {
        0 => ExitReason::Success,
        _ => ExitReason::Errored,
    };

    current.process().exit(ExitStatus::Code(status))?;
    Ok(SyscallResult::Exit(reason))
}
