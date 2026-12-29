use super::SyscallResult;
use super::pselect6::do_select;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::time::TimeSpec;
use crate::types::sys::time::TimeVal;
use crate::user::UserPtr;

pub fn sys_select(
    current: &Thread,
    nfds: c_int,
    readfds: usize,
    writefds: usize,
    exceptfds: usize,
    timeout: UserPtr<TimeVal>,
) -> Result<SyscallResult, Errno> {
    let timeout_ms = if timeout.is_null() {
        // Wait indefinitely.
        -1
    } else {
        let timeval = timeout.read()?;
        let Some(duration) = timeval.to_duration() else {
            return Err(Errno::EINVAL);
        };

        // Round up to milliseconds.
        let timespec = TimeSpec::from_duration(duration);
        let Some(millis) = timespec.to_millis_ceil() else {
            return Err(Errno::EINVAL);
        };

        millis
    };

    do_select(current, nfds, readfds, writefds, exceptfds, timeout_ms)
}
