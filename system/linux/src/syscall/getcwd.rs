use alloc::vec::Vec;
use core::cmp::min;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::limits::PATH_MAX;
use crate::types::size_t;
use crate::user::UserSlice;

pub fn sys_getcwd(current: &Thread, buf: usize, size: size_t) -> Result<SyscallResult, Errno> {
    let user_buf = UserSlice::<u8>::new(buf, size)?;

    let mut path = Vec::new();
    let path_len = min(size, PATH_MAX);
    if path.try_reserve_exact(path_len).is_err() {
        return Err(Errno::ENOMEM);
    }

    path.resize(path_len, 0);
    let cwd = current.process().cwd();
    let len = cwd.absolute_path(&mut path)?;
    user_buf.write(&path[..len])?;
    Ok(SyscallResult::Done(len as c_long))
}
