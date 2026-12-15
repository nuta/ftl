use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::user::UserPtr;

pub fn stat_fd(current: &Thread, fd: c_int) -> Result<Stat, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    file.stat()
}

pub fn sys_fstat(current: &Thread, fd: c_int, buf: UserPtr<Stat>) -> Result<SyscallResult, Errno> {
    let stat = stat_fd(current, fd)?;
    buf.write(&stat)?;
    Ok(SyscallResult::Done(0))
}
