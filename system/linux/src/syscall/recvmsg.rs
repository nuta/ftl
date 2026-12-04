use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::MsgHdr;
use crate::types::sys::socket::write_sockaddr;
use crate::vfs::IoVecSlice;
use crate::wait_queue::Sleep;

const SUPPORTED_FLAGS: c_int = MSG_DONTWAIT | MSG_NOSIGNAL;

pub fn sys_recvmsg(
    current: &Thread,
    fd: c_int,
    msg: *mut MsgHdr,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    if msg.is_null() {
        return Err(Errno::EFAULT);
    }

    let mut hdr = unsafe { msg.read_unaligned() };
    if hdr.msg_iov.is_null() {
        return Err(Errno::EFAULT);
    }

    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let iovec = IoVecSlice::new(hdr.msg_iov, hdr.msg_iovlen);
    let (n, addr) = file.recvmsg(
        &iovec,
        flags,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;

    if !hdr.msg_name.is_null() {
        write_sockaddr(hdr.msg_name, &mut hdr.msg_namelen, &addr.as_raw())?;
    }

    hdr.msg_controllen = 0;
    hdr.msg_flags = 0;
    unsafe { msg.write_unaligned(hdr) };

    Ok(SyscallResult::Done(n as c_long))
}
