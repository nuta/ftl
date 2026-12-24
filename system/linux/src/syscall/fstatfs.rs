use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::statfs::Statfs;
use crate::user::UserPtr;

pub fn sys_fstatfs(
    current: &Thread,
    fd: c_int,
    buf: UserPtr<Statfs>,
) -> Result<SyscallResult, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.file().clone()
    };

    let statfs = file.fs().statfs();
    buf.write(&statfs)?;
    Ok(SyscallResult::Done(0))
}
