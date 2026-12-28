use core::cmp::min;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

/// The maximum backlog.
const SOMAXCONN: usize = 4096;

pub fn sys_listen(current: &Thread, fd: c_int, backlog: c_int) -> Result<SyscallResult, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let backlog = match usize::try_from(backlog) {
        Ok(backlog) => min(backlog, SOMAXCONN),
        // Negative values are treated as the maximum.
        Err(_) => SOMAXCONN,
    };

    file.listen(backlog)?;
    Ok(SyscallResult::Done(0))
}
