use super::SyscallResult;
use super::poll::sys_poll;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::poll::PollFd;
use crate::types::sys::poll::nfds_t;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;

pub fn sys_ppoll(
    current: &Thread,
    fds: *mut PollFd,
    nfds: nfds_t,
    timeout: UserPtr<TimeSpec>,
) -> Result<SyscallResult, Errno> {
    let timeout_ms = if timeout.is_null() {
        // Wait indefinitely.
        -1
    } else {
        let timespec = timeout.read()?;
        let Some(millis) = timespec.to_millis_ceil() else {
            return Err(Errno::EINVAL);
        };

        millis
    };

    // TODO: Support sigmask.
    sys_poll(current, fds, nfds, timeout_ms)
}
