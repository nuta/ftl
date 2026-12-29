use super::SyscallResult;
use crate::open_file::RwFlags;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::user::UserBufMut;
use crate::vfs::Context;

pub fn sys_readv(
    current: &Thread,
    fd: c_int,
    iov: usize,
    iovcnt: c_int,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    if iovcnt == 0 {
        return Ok(SyscallResult::Done(0));
    }

    if iovcnt < 0 {
        return Err(Errno::EINVAL);
    }

    let mut buf = UserBufMut::new_iovecs(iov, iovcnt as usize)?;
    if buf.is_empty() {
        return Ok(SyscallResult::Done(0));
    }

    let ctx = Context::from_thread(current, &process);
    let n = file.read(ctx, &mut buf, RwFlags::empty())?;
    Ok(SyscallResult::Done(n as c_long))
}
