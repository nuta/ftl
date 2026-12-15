use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::user::UserCStr;

pub fn sys_chdir(current: &Thread, path: UserCStr) -> Result<SyscallResult, Errno> {
    let path = path.read_path()?;
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }

    current.process().chdir(&path)?;
    Ok(SyscallResult::Done(0))
}
