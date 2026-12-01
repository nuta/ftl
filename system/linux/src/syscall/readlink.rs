use core::cmp::min;
use core::ffi::CStr;
use core::slice;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::size_t;
use crate::vfs::INode;

pub fn sys_readlink(
    current: &Thread,
    path: *const u8,
    buf: *mut u8,
    bufsiz: size_t,
) -> Result<SyscallResult, Errno> {
    if bufsiz == 0 {
        return Err(Errno::EINVAL);
    }

    if path.is_null() || buf.is_null() {
        return Err(Errno::EFAULT);
    }

    let path = unsafe { CStr::from_ptr(path.cast()) }.to_bytes();
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let pnode = current.process().lookup_path_with(path, None, false)?;
    let INode::Symlink(symlink) = pnode.inode() else {
        return Err(Errno::EINVAL);
    };

    let target = symlink.readlink()?;
    let copy_len = min(target.len(), bufsiz);
    let bytes = unsafe { slice::from_raw_parts_mut(buf, copy_len) };
    bytes.copy_from_slice(&target[..copy_len]);
    Ok(SyscallResult::Done(copy_len as c_long))
}
