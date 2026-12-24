use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::sys::fcntl::FALLOC_FL_KEEP_SIZE;
use crate::types::sys::fcntl::O_ACCMODE;
use crate::types::sys::fcntl::O_RDONLY;
use crate::vfs::FallocateMode;

pub fn sys_fallocate(
    current: &Thread,
    fd: c_int,
    mode: c_int,
    offset: off_t,
    len: off_t,
) -> Result<SyscallResult, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    if offset < 0 || len <= 0 {
        return Err(Errno::EINVAL);
    }

    let mode = match mode {
        0 => FallocateMode::ExtendSize,
        FALLOC_FL_KEEP_SIZE => FallocateMode::KeepSize,
        _ => return Err(Errno::ENOTSUP),
    };

    let access_mode = file.flags() & O_ACCMODE;
    if access_mode == O_RDONLY {
        return Err(Errno::EBADF);
    }

    let Some(end) = offset.checked_add(len) else {
        return Err(Errno::EFBIG);
    };

    let Ok(end) = usize::try_from(end) else {
        return Err(Errno::EFBIG);
    };

    file.file().fallocate(end, mode)?;
    Ok(SyscallResult::Done(0))
}
