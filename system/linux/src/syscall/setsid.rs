use super::SyscallResult;
use super::getpid::sys_getpid;
use crate::thread::Thread;
use crate::types::errno::Errno;

pub fn sys_setsid(current: &Thread) -> Result<SyscallResult, Errno> {
    // TODO: Implement process groups and sessions.
    sys_getpid(current)
}
