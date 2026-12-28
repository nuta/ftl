use alloc::sync::Arc;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::epoll::EPOLL_CTL_ADD;
use crate::types::sys::epoll::EPOLL_CTL_DEL;
use crate::types::sys::epoll::EPOLL_CTL_MOD;
use crate::types::sys::epoll::EpollEvent;
use crate::user::UserPtr;

pub fn sys_epoll_ctl(
    current: &Thread,
    epfd: c_int,
    op: c_int,
    fd: c_int,
    event: UserPtr<EpollEvent>,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let (epfile, file) = {
        let fd_table = process.fd_table().lock();
        (fd_table.get(epfd)?.clone(), fd_table.get(fd)?.clone())
    };

    if file.is_seekable() {
        // Regular files and directories are always ready.
        return Err(Errno::EPERM);
    }

    if Arc::ptr_eq(&epfile, &file) {
        // Epoll cannot watch itself.
        return Err(Errno::EINVAL);
    }

    let epoll = epfile.as_epoll().ok_or(Errno::EINVAL)?;
    match op {
        EPOLL_CTL_ADD => {
            let event = event.read()?;
            epoll.add(fd, event, file)?
        }
        EPOLL_CTL_MOD => {
            let event = event.read()?;
            epoll.modify(fd, event)?
        }
        EPOLL_CTL_DEL => epoll.delete(fd)?,
        _ => return Err(Errno::EINVAL),
    }

    Ok(SyscallResult::Done(0))
}
