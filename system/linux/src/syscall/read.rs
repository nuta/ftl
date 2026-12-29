use super::SyscallResult;
use crate::open_file::RwFlags;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::user::UserBufMut;
use crate::vfs::Context;

pub fn sys_read(
    current: &Thread,
    fd: c_int,
    buf: usize,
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

    let mut buf = UserBufMut::new_user(buf, count)?;
    let ctx = Context::from_thread(current, &process);
    let n = file.read(ctx, &mut buf, RwFlags::empty())?;
    Ok(SyscallResult::Done(n as c_long))
}
