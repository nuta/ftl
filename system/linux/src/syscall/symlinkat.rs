use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;
use crate::vfs::INode;

pub fn sys_symlinkat(
    current: &Thread,
    target: UserCStr,
    dirfd: c_int,
    path: UserCStr,
) -> Result<SyscallResult, Errno> {
    let target = target.read_path()?;
    let path = path.read_path()?;
    if target.is_empty() || path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let process = current.process();
    let dirfd = if dirfd == AT_FDCWD { None } else { Some(dirfd) };
    let (parent, name) = process.lookup_parent(&path, dirfd)?;
    if name.is_empty() || name == b"." || name == b".." {
        return Err(Errno::EEXIST);
    }

    let INode::Dir(dir) = parent.inode() else {
        return Err(Errno::ENOTDIR);
    };

    dir.symlink(name, &target)?;
    Ok(SyscallResult::Done(0))
}
