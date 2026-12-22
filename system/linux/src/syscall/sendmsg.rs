use super::SyscallResult;
use crate::open_file::OpenFile;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::MsgHdr;
use crate::types::sys::socket::SockAddr;
use crate::user::UserBuf;
use crate::user::UserPtr;
use crate::user::UserSlice;
use crate::vfs::Context;

pub(super) const SUPPORTED_FLAGS: c_int = MSG_DONTWAIT | MSG_NOSIGNAL;

pub(super) fn do_sendmsg(
    current: &Thread,
    file: &OpenFile,
    hdr: &MsgHdr,
    flags: c_int,
) -> Result<usize, Errno> {
    let dest = if hdr.msg_name.is_null() {
        None
    } else {
        let name = UserSlice::new(hdr.msg_name.addr(), hdr.msg_namelen as usize)?;
        Some(SockAddr::parse(name)?)
    };

    let process = current.process();
    let ctx = Context::from_thread(current, &process);
    let mut buf = UserBuf::new_iovecs(hdr.msg_iov.addr(), hdr.msg_iovlen)?;
    file.sendmsg(ctx, &mut buf, dest, flags)
}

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
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let n = do_sendmsg(current, &file, &hdr, flags)?;
    Ok(SyscallResult::Done(n as c_long))
}
