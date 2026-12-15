use super::SyscallResult;
use super::fstat::stat_fd;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_EMPTY_PATH;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::types::sys::fcntl::AT_NO_AUTOMOUNT;
use crate::types::sys::fcntl::AT_SYMLINK_NOFOLLOW;
use crate::types::sys::stat::Stat;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub fn stat_path(
    current: &Thread,
    dirfd: c_int,
    path: UserCStr,
    flags: c_int,
) -> Result<Stat, Errno> {
    if flags & !(AT_EMPTY_PATH | AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT) != 0 {
        // Unsupported flags.
        return Err(Errno::EINVAL);
    }

    let path = path.read_path()?;
    if path.is_empty() {
        if flags & AT_EMPTY_PATH == 0 {
            return Err(Errno::ENOENT);
        }

        if dirfd != AT_FDCWD {
            // If the path is empty and dirfd != AT_FDCWD, it is treated as a
            // fsstat of the dirfd.
            return stat_fd(current, dirfd);
        }
    }

    let dirfd = if dirfd == AT_FDCWD { None } else { Some(dirfd) };
    let follow = flags & AT_SYMLINK_NOFOLLOW == 0;
    let pnode = current.process().lookup_path_with(&path, dirfd, follow)?;
    pnode.inode().stat()
}

pub fn sys_newfstatat(
    current: &Thread,
    dirfd: c_int,
    path: UserCStr,
    buf: UserPtr<Stat>,
    flags: c_int,
) -> Result<SyscallResult, Errno> {
    let stat = stat_path(current, dirfd, path, flags)?;
    buf.write(&stat)?;
    Ok(SyscallResult::Done(0))
}
