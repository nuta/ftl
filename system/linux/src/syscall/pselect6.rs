use alloc::vec::Vec;

use super::SyscallResult;
use super::poll::poll;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLERR;
use crate::types::sys::poll::POLLHUP;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLNVAL;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::poll::PollFd;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;
use crate::user::UserSlice;

const FD_SETSIZE: usize = 1024;

struct FdSet {
    user_slice: Option<UserSlice<u8>>,
    bits: Vec<u8>,
}

impl FdSet {
    fn from_user(set: usize, nfds: usize) -> Result<Self, Errno> {
        if set == 0 {
            return Ok(Self {
                user_slice: None,
                bits: Vec::new(),
            });
        }

        // Read the bits from the user.
        let slice = UserSlice::new(set, nfds.div_ceil(8))?;
        let bits = slice.read_to_vec()?;
        Ok(Self {
            user_slice: Some(slice),
            bits,
        })
    }

    fn contains(&self, fd: usize) -> bool {
        match self.bits.get(fd / 8) {
            Some(byte) => byte & (1 << (fd % 8)) != 0,
            None => false,
        }
    }

    fn insert(&mut self, fd: usize) {
        self.bits[fd / 8] |= 1 << (fd % 8);
    }

    fn clear(&mut self) {
        self.bits.fill(0);
    }

    fn write_to_user(&self) -> Result<(), Errno> {
        let Some(user) = &self.user_slice else {
            return Ok(());
        };

        user.write(&self.bits)
    }
}

pub fn do_select(
    current: &Thread,
    nfds: c_int,
    readfds: usize,
    writefds: usize,
    exceptfds: usize,
    timeout_ms: c_int,
) -> Result<SyscallResult, Errno> {
    let Ok(nfds) = usize::try_from(nfds) else {
        return Err(Errno::EINVAL);
    };

    if nfds > FD_SETSIZE {
        return Err(Errno::EINVAL);
    }

    let readfds_addr = readfds;
    let writefds_addr = writefds;
    let exceptfds_addr = exceptfds;
    let mut readfds = FdSet::from_user(readfds_addr, nfds)?;
    let mut writefds = FdSet::from_user(writefds_addr, nfds)?;
    let mut exceptfds = FdSet::from_user(exceptfds_addr, nfds)?;

    // Convert the sets into Vec<PollFd>.
    let mut fds = Vec::new();
    for fd in 0..nfds {
        let mut events = 0;
        if readfds.contains(fd) {
            events |= POLLIN;
        }

        if writefds.contains(fd) {
            events |= POLLOUT;
        }

        if events != 0 {
            fds.push(PollFd {
                fd: fd as c_int,
                events,
                revents: 0,
            });
        }
    }

    poll(current, &mut fds, timeout_ms)?;

    // Clear the fd sets before writing file descriptors.
    readfds.clear();
    writefds.clear();
    exceptfds.clear();

    // Write back ready file descriptors.
    let mut n: c_long = 0;
    for e in &fds {
        if e.revents & POLLNVAL != 0 {
            return Err(Errno::EBADF);
        }

        let fd = e.fd as usize;

        if e.events & POLLIN != 0 && e.revents & (POLLIN | POLLHUP | POLLERR) != 0 {
            readfds.insert(fd);
            n += 1;
        }

        if e.events & POLLOUT != 0 && e.revents & (POLLOUT | POLLERR) != 0 {
            writefds.insert(fd);
            n += 1;
        }
    }

    readfds.write_to_user()?;
    writefds.write_to_user()?;
    exceptfds.write_to_user()?;
    Ok(SyscallResult::Done(n))
}

pub fn sys_pselect6(
    current: &Thread,
    nfds: c_int,
    readfds: usize,
    writefds: usize,
    exceptfds: usize,
    timeout: UserPtr<TimeSpec>,
) -> Result<SyscallResult, Errno> {
    let timeout_ms = if timeout.is_null() {
        // Wait indefinitely.
        -1
    } else {
        let timespec = timeout.read()?;
        // Round up to milliseconds, as defined in pselect(2).
        let Some(millis) = timespec.to_millis_ceil() else {
            return Err(Errno::EINVAL);
        };

        millis
    };

    // TODO: Support sigmask.
    do_select(current, nfds, readfds, writefds, exceptfds, timeout_ms)
}
