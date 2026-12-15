use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::AT_FDCWD;
use crate::user::UserCStr;

pub fn sys_fchmodat(
    current: &Thread,
    dirfd: c_int,
    path: UserCStr,
    mode: u32,
) -> Result<SyscallResult, Errno> {
    let path = path.read_path()?;
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let dirfd = if dirfd == AT_FDCWD { None } else { Some(dirfd) };

    let pnode = current.process().lookup_path(&path, dirfd)?;
    pnode.inode().chmod(mode)?;
    Ok(SyscallResult::Done(0))
}
