use super::SyscallResult;
use crate::open_file::RwFlags;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::user::UserBuf;
use crate::vfs::Context;

pub fn sys_pwritev2(
    current: &Thread,
    fd: c_int,
    iov: usize,
    iovcnt: c_int,
    offset: off_t,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    if offset < -1 {
        return Err(Errno::EINVAL);
    }

    let Ok(iovcnt) = usize::try_from(iovcnt) else {
        return Err(Errno::EINVAL);
    };

    let flags = RwFlags::from_raw(flags)?;
    if iovcnt == 0 {
        return Ok(SyscallResult::Done(0));
    }

    let mut buf = UserBuf::new_iovecs(iov, iovcnt)?;
    if buf.is_empty() {
        return Ok(SyscallResult::Done(0));
    }

    let ctx = Context::from_thread(current, &process);
    let n = if offset == -1 {
        // Use the current file position.
        file.write(ctx, &mut buf, flags)?
    } else {
        file.pwrite(ctx, &mut buf, offset as usize, flags)?
    };

    if flags.sync() {
        match file.file().fsync() {
            Ok(()) => {}
            // Nothing to sync, such as pipes and sockets.
            Err(Errno::EINVAL) => {}
            Err(error) => return Err(error),
        }
    }

    Ok(SyscallResult::Done(n as c_long))
}
