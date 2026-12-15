use core::cmp::min;
use core::mem::size_of;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_getsockopt(
    current: &Thread,
    fd: c_int,
    level: c_int,
    optname: c_int,
    optval: UserPtr<c_int>,
    optlen: UserPtr<u32>,
) -> Result<SyscallResult, Errno> {
    let file = {
        let process = current.process();
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    let value = file.getsockopt(level, optname)?;

    // Truncate the copy length to the user-provided buffer size.
    let buf_len = optlen.read()? as usize;
    let copy_len = min(buf_len, size_of::<c_int>());
    optval.write_partially(&value, copy_len)?;
    optlen.write(&(copy_len as u32))?;

    Ok(SyscallResult::Done(0))
}
