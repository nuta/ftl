use core::ptr;

use super::SyscallResult;
use super::pselect6::sys_pselect6;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::time::TimeSpec;
use crate::types::sys::time::TimeVal;

pub fn sys_select(
    current: &Thread,
    nfds: c_int,
    readfds: *mut u8,
    writefds: *mut u8,
    exceptfds: *mut u8,
    timeout: *const TimeVal,
) -> Result<SyscallResult, Errno> {
    if timeout.is_null() {
        return sys_pselect6(current, nfds, readfds, writefds, exceptfds, ptr::null());
    }

    // Read the timeout.
    let timespec = {
        let timeval = unsafe { *timeout };
        let Some(nanos) = timeval.to_nanos() else {
            return Err(Errno::EINVAL);
        };

        TimeSpec::from_nanos(nanos)
    };

    sys_pselect6(current, nfds, readfds, writefds, exceptfds, &timespec)
}
