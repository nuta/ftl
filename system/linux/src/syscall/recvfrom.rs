use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::types::sys::socket::SockAddrRaw;
use crate::types::sys::socket::write_sockaddr;
use crate::user::UserBufMut;
use crate::user::UserPtr;
use crate::vfs::Context;
use crate::vfs::RecvFlags;

pub fn sys_recvfrom(
    current: &Thread,
    fd: c_int,
    buf: usize,
    len: size_t,
    flags: c_int,
    src_addr: UserPtr<SockAddrRaw>,
    addr_len: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    let flags = RecvFlags::from_raw(flags)?;
    let mut buf = UserBufMut::new_user(buf, len)?;
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let (len, addr) = file.recvmsg(Context::from_thread(current, &process), &mut buf, flags)?;
    if !src_addr.is_null() {
        write_sockaddr(src_addr, addr_len, &addr)?;
    }

    let n = if flags.trunc() {
        len.message_len
    } else {
        len.copied_len
    };
    Ok(SyscallResult::Done(n as c_long))
}
