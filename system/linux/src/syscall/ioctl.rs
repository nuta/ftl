use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::O_NONBLOCK;
use crate::types::sys::ioctl::FIONBIO;
use crate::user::UserPtr;

pub fn sys_ioctl(
    current: &Thread,
    fd: c_int,
    cmd: c_ulong,
    arg: usize,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    // Turns on/off the non-blocking mode.
    if cmd == FIONBIO {
        let nonblocking = UserPtr::<c_int>::new(arg).read()?;
        let flags = if nonblocking != 0 { O_NONBLOCK } else { 0 };
        file.set_status_flags(flags)?;
        return Ok(SyscallResult::Done(0));
    }

    let retval = file.ioctl(cmd, arg)?;
    Ok(SyscallResult::Done(retval))
}
