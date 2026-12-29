use super::SyscallResult;
use crate::open_file::DirentFormat;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::user::UserBufMut;

pub fn sys_getdents64(
    current: &Thread,
    fd: c_int,
    dirp: usize,
    count: size_t,
) -> Result<SyscallResult, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let mut buf = UserBufMut::new_user(dirp, count)?;
    let n = file.getdents(&mut buf, DirentFormat::Dirent64)?;
    Ok(SyscallResult::Done(n as c_long))
}
