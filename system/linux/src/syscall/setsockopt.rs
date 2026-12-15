use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserSlice;

pub fn sys_setsockopt(
    current: &Thread,
    fd: c_int,
    level: c_int,
    optname: c_int,
    optval: usize,
    optlen: usize,
) -> Result<SyscallResult, Errno> {
    let optval = UserSlice::new(optval, optlen)?;
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    file.setsockopt(level, optname, optval)?;
    Ok(SyscallResult::Done(0))
}
