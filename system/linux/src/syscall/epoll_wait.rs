use alloc::vec::Vec;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::epoll::EpollEvent;
use crate::user::UserSlice;
use crate::wait_queue::Sleep;

pub fn sys_epoll_wait(
    current: &Thread,
    epfd: c_int,
    events: usize,
    max_events: c_int,
    timeout: c_int,
) -> Result<SyscallResult, Errno> {
    let Ok(max_events) = usize::try_from(max_events) else {
        return Err(Errno::EINVAL);
    };

    if max_events == 0 {
        return Err(Errno::EINVAL);
    }

    let user_events = UserSlice::<EpollEvent>::new(events, max_events)?;
    let process = current.process();
    let epfile = {
        let fd_table = process.fd_table().lock();
        fd_table.get(epfd)?.clone()
    };

    let mut events = Vec::new();
    if events.try_reserve_exact(max_events).is_err() {
        return Err(Errno::ENOMEM);
    }

    let empty = EpollEvent { events: 0, data: 0 };
    events.resize(max_events, empty);

    let epoll = epfile.as_epoll().ok_or(Errno::EINVAL)?;
    let n = epoll.wait(
        &mut events,
        timeout,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;

    user_events.write(&events[..n])?;
    Ok(SyscallResult::Done(n as c_long))
}
