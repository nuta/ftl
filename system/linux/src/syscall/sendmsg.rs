use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::MsgHdr;
use crate::types::sys::socket::SockAddr;
use crate::user::UserPtr;
use crate::user::UserSlice;
use crate::vfs::IoVecSlice;
use crate::wait_queue::Sleep;

const SUPPORTED_FLAGS: c_int = MSG_DONTWAIT | MSG_NOSIGNAL;

pub fn sys_sendmsg(
    current: &Thread,
    fd: c_int,
    msg: UserPtr<MsgHdr>,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    if flags & !SUPPORTED_FLAGS != 0 {
        return Err(Errno::EINVAL);
    }

    let hdr = msg.read()?;
    if hdr.msg_iov.is_null() {
        return Err(Errno::EFAULT);
    }

    let dest = if hdr.msg_name.is_null() {
        None
    } else {
        let name = UserSlice::new(hdr.msg_name.addr(), hdr.msg_namelen as usize)?;
        Some(SockAddr::parse(name)?)
    };

    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let iovec = IoVecSlice::new(hdr.msg_iov, hdr.msg_iovlen);
    let n = file.sendmsg(
        &iovec,
        dest,
        flags,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;
    Ok(SyscallResult::Done(n as c_long))
}
