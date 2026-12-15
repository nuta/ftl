use super::SyscallResult;
use super::accept4::sys_accept4;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::socket::SockAddrIn;
use crate::user::UserPtr;

pub fn sys_accept(
    current: &Thread,
    fd: c_int,
    addr: UserPtr<SockAddrIn>,
    addr_len: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    sys_accept4(current, fd, addr, addr_len, 0)
}
