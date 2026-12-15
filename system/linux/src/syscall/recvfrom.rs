use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::SockAddrIn;
use crate::types::sys::socket::write_sockaddr;
use crate::types::sys::uio::IoVec;
use crate::user::UserPtr;
use crate::vfs::IoVecSlice;
use crate::wait_queue::Sleep;

const SUPPORTED_FLAGS: c_int = MSG_DONTWAIT | MSG_NOSIGNAL;

pub fn sys_recvfrom(
    current: &Thread,
    fd: c_int,
    buf: *mut c_void,
    len: size_t,
    flags: c_int,
    src_addr: UserPtr<SockAddrIn>,
    addr_len: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    if buf.is_null() {
        return Err(Errno::EFAULT);
    }

    let iovec = IoVec {
        iov_base: buf as usize,
        iov_len: len,
    };

    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let (n, addr) = file.recvmsg(
        &IoVecSlice::new(&iovec, 1),
        flags,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;
    if !src_addr.is_null() {
        write_sockaddr(src_addr, addr_len, &addr.as_raw())?;
    }

    Ok(SyscallResult::Done(n as c_long))
}
