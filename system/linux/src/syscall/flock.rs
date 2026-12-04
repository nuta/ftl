use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::LOCK_EX;
use crate::types::sys::fcntl::LOCK_NB;
use crate::types::sys::fcntl::LOCK_SH;
use crate::types::sys::fcntl::LOCK_UN;
use crate::vfs::FileLockMode;
use crate::wait_queue::Sleep;

pub fn sys_flock(current: &Thread, fd: c_int, operation: c_int) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let cmd = operation & !LOCK_NB;
    let mode = match cmd {
        LOCK_SH => FileLockMode::Shared,
        LOCK_EX => FileLockMode::Exclusive,
        LOCK_UN => {
            file.funlock();
            return Ok(SyscallResult::Done(0));
        }
        _ => {
            return Err(Errno::EINVAL);
        }
    };

    let nonblocking = operation & LOCK_NB != 0;
    file.flock(
        mode,
        nonblocking,
        Sleep::Interruptible {
            thread: current,
            process: &process,
        },
    )?;
    Ok(SyscallResult::Done(0))
}
