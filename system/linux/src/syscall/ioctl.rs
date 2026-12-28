use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::ioctl::FIONBIO;
use crate::types::sys::ioctl::FIONREAD;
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

    let retval = match cmd {
        // Turns on/off the non-blocking mode.
        FIONBIO => {
            let nonblocking = UserPtr::<c_int>::new(arg).read()?;
            file.set_nonblocking(nonblocking != 0);
            0
        }
        // Returns the number of bytes in the receive buffer.
        FIONREAD => {
            let len = file.readable_len()?;
            UserPtr::<c_int>::new(arg).write(&(len as c_int))?;
            0
        }
        _ => file.ioctl(cmd, arg)?,
    };

    Ok(SyscallResult::Done(retval))
}
