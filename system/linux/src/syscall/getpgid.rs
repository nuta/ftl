use super::SyscallResult;
use super::getpid::sys_getpid;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

pub fn sys_getpgid(current: &Thread, pid: c_int) -> Result<SyscallResult, Errno> {
    if pid != 0 && pid != current.process().id().as_int() {
        // TODO: Implement searching for the process group ID for other processes.
        return Err(Errno::ESRCH);
    }

    sys_getpid(current)
}
