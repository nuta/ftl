use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::socket::SockAddr;
use crate::user::UserSlice;

pub fn sys_bind(
    current: &Thread,
    fd: c_int,
    addr: usize,
    addr_len: usize,
) -> Result<SyscallResult, Errno> {
    let addr = SockAddr::parse(UserSlice::new(addr, addr_len)?)?;
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    file.bind(addr)?;
    Ok(SyscallResult::Done(0))
}
