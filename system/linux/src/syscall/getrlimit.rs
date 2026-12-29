use super::SyscallResult;
use super::prlimit64::sys_prlimit64;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::resource::RLimit;
use crate::user::UserPtr;

pub fn sys_getrlimit(
    current: &Thread,
    resource: u32,
    limit: UserPtr<RLimit>,
) -> Result<SyscallResult, Errno> {
    if limit.is_null() {
        return Err(Errno::EFAULT);
    }

    sys_prlimit64(current, 0, resource, UserPtr::new(0), limit)
}
