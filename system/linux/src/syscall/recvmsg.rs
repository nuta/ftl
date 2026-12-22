use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::socket::MSG_TRUNC;
use crate::types::sys::socket::MsgHdr;
use crate::user::UserBufMut;
use crate::user::UserPtr;
use crate::vfs::Context;
use crate::vfs::RecvFlags;

pub fn sys_recvmsg(
    current: &Thread,
    fd: c_int,
    msg: UserPtr<MsgHdr>,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    let flags = RecvFlags::from_raw(flags)?;
    let mut hdr = msg.read()?;

    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let mut buf = UserBufMut::new_iovecs(hdr.msg_iov.addr(), hdr.msg_iovlen)?;
    let (len, addr) = file.recvmsg(Context::from_thread(current, &process), &mut buf, flags)?;

    if !hdr.msg_name.is_null() {
        let name_len = addr.write_to(hdr.msg_name.addr(), hdr.msg_namelen as usize)?;
        hdr.msg_namelen = name_len as u32;
    }

    hdr.msg_controllen = 0;
    hdr.msg_flags = if len.message_len > len.copied_len {
        MSG_TRUNC
    } else {
        0
    };
    msg.write(&hdr)?;

    let n = if flags.trunc() {
        len.message_len
    } else {
        len.copied_len
    };
    Ok(SyscallResult::Done(n as c_long))
}
