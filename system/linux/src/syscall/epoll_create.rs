use super::SyscallResult;
use super::epoll_create1::sys_epoll_create1;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;

pub fn sys_epoll_create(current: &Thread, size: c_int) -> Result<SyscallResult, Errno> {
    if size <= 0 {
        return Err(Errno::EINVAL);
    }

    sys_epoll_create1(current, 0)
}
