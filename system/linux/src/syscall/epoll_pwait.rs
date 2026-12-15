use super::SyscallResult;
use super::epoll_wait::sys_epoll_wait;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_void;
use crate::types::errno::Errno;

pub fn sys_epoll_pwait(
    current: &Thread,
    epfd: c_int,
    events: usize,
    max_events: c_int,
    timeout: c_int,
    _sigmask: *const c_void,
) -> Result<SyscallResult, Errno> {
    // TODO: Implement signmask
    sys_epoll_wait(current, epfd, events, max_events, timeout)
}
