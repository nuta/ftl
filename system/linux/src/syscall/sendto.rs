use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::uio::IoVec;
use crate::user::UserSlice;
use crate::vfs::IoVecSlice;
use crate::wait_queue::Sleep;

const SUPPORTED_FLAGS: c_int = MSG_DONTWAIT | MSG_NOSIGNAL;

pub fn sys_sendto(
    current: &Thread,
    fd: c_int,
    buf: *const c_void,
    len: size_t,
    flags: c_int,
    dest_addr: usize,
    addr_len: usize,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    if buf.is_null() {
        return Err(Errno::EFAULT);
    }

    let dest = if dest_addr == 0 {
        None
    } else {
        let dest_addr = UserSlice::new(dest_addr, addr_len)?;
        Some(SockAddr::parse(dest_addr)?)
    };

    let iovec = IoVec {
        iov_base: buf as usize,
        iov_len: len,
    };

    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let n = file.sendmsg(
        &IoVecSlice::new(&iovec, 1),
        dest,
        flags,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;
    Ok(SyscallResult::Done(n.try_into().unwrap())) // TODO: Better type for sendto return value (usize, but won't exceed c_long)
}
