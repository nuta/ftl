use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::user::UserCStr;
use crate::vfs::INode;

pub fn sys_truncate(current: &Thread, path: UserCStr, len: off_t) -> Result<SyscallResult, Errno> {
    let Ok(len) = usize::try_from(len) else {
        return Err(Errno::EINVAL);
    };

    let path = path.read_path()?;
    let pnode = current.process().lookup_path(&path, None)?;
    let INode::File(file) = pnode.inode() else {
        return Err(Errno::EISDIR);
    };

    file.truncate(len)?;
    Ok(SyscallResult::Done(0))
}
