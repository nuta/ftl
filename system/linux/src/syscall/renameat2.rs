use core::ffi::CStr;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_unsigned;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::types::sys::fcntl::RENAME_EXCHANGE;
use crate::types::sys::fcntl::RENAME_NOREPLACE;
use crate::vfs::INode;
use crate::vfs::RenameMode;
use crate::vfs::is_same_fs;

/// Reads a NULL-termianted string, without trailing slashes.
fn read_path<'a>(path: *const u8) -> Result<&'a [u8], Errno> {
    if path.is_null() {
        return Err(Errno::EFAULT);
    }

    let mut path = unsafe { CStr::from_ptr(path.cast()) }.to_bytes();
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    while path.len() > 1 && path.ends_with(b"/") {
        path = &path[..path.len() - 1];
    }

    Ok(path)
}

fn is_special_name(name: &[u8]) -> bool {
    name.is_empty() || name == b"." || name == b".."
}

pub fn sys_renameat2(
    current: &Thread,
    old_dirfd: c_int,
    old_path: *const u8,
    new_dirfd: c_int,
    new_path: *const u8,
    flags: c_unsigned,
) -> Result<SyscallResult, Errno> {
    let mode = match flags {
        0 => RenameMode::Replace,
        RENAME_NOREPLACE => RenameMode::NoReplace,
        RENAME_EXCHANGE => RenameMode::Exchange,
        _ => return Err(Errno::EINVAL),
    };

    let old_path = read_path(old_path)?;
    let new_path = read_path(new_path)?;

    let old_dirfd = if old_dirfd == AT_FDCWD {
        None
    } else {
        Some(old_dirfd)
    };
    let new_dirfd = if new_dirfd == AT_FDCWD {
        None
    } else {
        Some(new_dirfd)
    };

    let process = current.process();
    let (old_parent, old_name) = process.lookup_parent(old_path, old_dirfd)?;
    let (new_parent, new_name) = process.lookup_parent(new_path, new_dirfd)?;
    if is_special_name(old_name) {
        return Err(Errno::EBUSY);
    }

    if is_special_name(new_name) {
        return Err(Errno::EBUSY);
    }

    let INode::Dir(old_dir) = old_parent.inode() else {
        return Err(Errno::ENOTDIR);
    };

    let INode::Dir(dest_dir) = new_parent.inode() else {
        return Err(Errno::ENOTDIR);
    };

    if !is_same_fs(old_dir.fs(), dest_dir.fs()) {
        return Err(Errno::EXDEV);
    }

    old_dir.rename(old_name, dest_dir.as_ref(), new_name, mode)?;
    Ok(SyscallResult::Done(0))
}
