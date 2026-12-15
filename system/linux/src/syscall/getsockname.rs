use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::socket::SockAddrIn;
use crate::types::sys::socket::write_sockaddr;
use crate::user::UserPtr;

pub fn sys_getsockname(
    current: &Thread,
    fd: c_int,
    addr: UserPtr<SockAddrIn>,
    addr_len: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    if addr.is_null() {
        return Err(Errno::EFAULT);
    }

    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let sockaddr = file.local_addr()?;
    write_sockaddr(addr, addr_len, &sockaddr.as_raw())?;
    Ok(SyscallResult::Done(0))
}
