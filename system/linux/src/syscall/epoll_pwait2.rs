use super::SyscallResult;
use super::epoll_wait::sys_epoll_wait;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;

pub fn sys_epoll_pwait2(
    current: &Thread,
    epfd: c_int,
    events: usize,
    max_events: c_int,
    timeout: UserPtr<TimeSpec>,
    _sigmask: *const c_void,
) -> Result<SyscallResult, Errno> {
    let timeout_ms = if timeout.is_null() {
        // Wait indefinitely.
        -1
    } else {
        let timespec = timeout.read()?;
        timespec.to_millis_ceil().ok_or(Errno::EINVAL)?
    };

    // TODO: Support sigmask.
    sys_epoll_wait(current, epfd, events, max_events, timeout_ms)
}
