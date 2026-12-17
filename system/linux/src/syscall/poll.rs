use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl_types::time::Duration;

use super::SyscallResult;
use crate::open_file::OpenFile;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLERR;
use crate::types::sys::poll::POLLHUP;
use crate::types::sys::poll::POLLNVAL;
use crate::types::sys::poll::PollFd;
use crate::types::sys::poll::nfds_t;
use crate::user::UserSlice;
use crate::wait_queue::WaitSet;

pub fn sys_poll(
    current: &Thread,
    fds: usize,
    nfds: nfds_t,
    timeout: c_int,
) -> Result<SyscallResult, Errno> {
    let nfds = nfds as usize;
    if nfds > current.process().fd_table().lock().capacity() {
        return Err(Errno::EINVAL);
    }

    let user_fds = UserSlice::<PollFd>::new(fds, nfds)?;
    let mut fds = user_fds.read_to_vec()?;
    let n = poll(current, &mut fds, timeout)?;
    user_fds.write(&fds)?;
    Ok(SyscallResult::Done(n))
}

pub fn poll(current: &Thread, fds: &mut [PollFd], timeout: c_int) -> Result<c_long, Errno> {
    if fds.is_empty() {
        return Ok(0);
    }

    let process = current.process();

    // Open files to be polled.
    let mut files = Vec::new();
    if files.try_reserve_exact(fds.len()).is_err() {
        return Err(Errno::ENOMEM);
    }

    let fd_table = process.fd_table().lock();
    let mut bad_fds: c_long = 0;
    for e in fds.iter_mut() {
        if e.fd < 0 {
            e.revents = 0;
            files.push(None);
            continue;
        }

        match fd_table.get(e.fd) {
            Ok(file) => files.push(Some(file.clone())),
            Err(_) => {
                e.revents = POLLNVAL;
                bad_fds += 1;
            }
        }
    }
    drop(fd_table);

    if bad_fds > 0 {
        return Ok(bad_fds);
    }

    let n = scan_pollfds(fds, &files)?;
    if n > 0 || timeout == 0 {
        return Ok(n);
    }

    let deadline = if let Ok(timeout) = timeout.try_into() {
        let duration = Duration::from_millis(timeout);
        Some(MonoTime::now() + duration)
    } else {
        None
    };

    // Subscribe to the files' wait queues.
    let mut wait_set = WaitSet::new(current);
    wait_set.subscribe(process.signal_wait_queue());
    for file in &files {
        let Some(file) = file else {
            continue;
        };

        if let Some(wait_queue) = file.wait_queue() {
            wait_set.subscribe(wait_queue);
        }
    }

    loop {
        if current.is_interrupted() {
            return Err(Errno::EINTR);
        }

        let n = scan_pollfds(fds, &files)?;
        if n > 0 {
            return Ok(n);
        }

        // No ready entries. Wait for events.
        if let Some(deadline) = deadline {
            if wait_set.wait_until(deadline)? {
                return Ok(0);
            }
        } else {
            wait_set.wait()?;
        }
    }
}

/// Scans entries, updates them, and returns the number of ready entries.
fn scan_pollfds(fds: &mut [PollFd], files: &[Option<Arc<OpenFile>>]) -> Result<c_long, Errno> {
    let mut n = 0;
    for (e, file) in fds.iter_mut().zip(files) {
        e.revents = 0;
        let Some(file) = file else {
            continue;
        };

        // Check the file's status. If POLLERR/POLLHUP is set, report regardless of
        // the events mask.
        let latest = file.poll()?;
        e.revents = latest & (e.events | POLLERR | POLLHUP);
        if e.revents != 0 {
            n += 1;
        }
    }

    Ok(n)
}
