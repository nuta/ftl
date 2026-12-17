use core::slice;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::vfs::Context;

pub fn sys_read(
    current: &Thread,
    fd: c_int,
    buf: *mut c_void,
    count: size_t,
) -> Result<SyscallResult, Errno> {
    let process = current.process();
    let file = {
        let fd_table = process.fd_table().lock();
        fd_table.get(fd)?.clone()
    };

    if count == 0 {
        return Ok(SyscallResult::Done(0));
    }

    if buf.is_null() {
        return Err(Errno::EFAULT);
    }

    let bytes = unsafe { slice::from_raw_parts_mut(buf.cast::<u8>(), count) };
    Ok(SyscallResult::Done(
        file.read(Context::from_thread(current, &process), bytes)? as c_long,
    ))
}
