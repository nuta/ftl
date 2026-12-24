use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::statfs::Statfs;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub fn sys_statfs(
    current: &Thread,
    path: UserCStr,
    buf: UserPtr<Statfs>,
) -> Result<SyscallResult, Errno> {
    let path = path.read_path()?;
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    let pnode = current.process().lookup_path(&path, None)?;
    let statfs = pnode.inode().fs().statfs();
    buf.write(&statfs)?;
    Ok(SyscallResult::Done(0))
}
