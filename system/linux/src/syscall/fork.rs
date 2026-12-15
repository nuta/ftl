use super::SyscallResult;
use super::clone::sys_clone;
use crate::arch::SyscallFrame;
use crate::thread::Thread;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::signal::SIGCHLD;
use crate::user::UserPtr;

pub fn sys_fork(current: &Thread, frame: &SyscallFrame) -> Result<SyscallResult, Errno> {
    sys_clone(
        current,
        frame,
        SIGCHLD as c_ulong,
        0,
        UserPtr::new(0),
        UserPtr::new(0),
        0,
    )
}
