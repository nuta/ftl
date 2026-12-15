use core::cmp::min;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::user::UserCStr;
use crate::user::UserSlice;
use crate::vfs::INode;

pub fn sys_readlink(
    current: &Thread,
    path: UserCStr,
    buf: usize,
    bufsiz: size_t,
) -> Result<SyscallResult, Errno> {
    if bufsiz == 0 {
        return Err(Errno::EINVAL);
    }

    let path = path.read_path()?;
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let pnode = current.process().lookup_path_with(&path, None, false)?;
    let INode::Symlink(symlink) = pnode.inode() else {
        return Err(Errno::EINVAL);
    };

    let target = symlink.readlink()?;
    let copy_len = min(target.len(), bufsiz);
    UserSlice::new(buf, copy_len)?.write(&target[..copy_len])?;
    Ok(SyscallResult::Done(copy_len as c_long))
}
