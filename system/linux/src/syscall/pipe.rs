use super::SyscallResult;
use super::pipe2::sys_pipe2;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::user::UserPtr;

pub fn sys_pipe(current: &Thread, pipefd: UserPtr<[c_int; 2]>) -> Result<SyscallResult, Errno> {
    sys_pipe2(current, pipefd, 0)
}
