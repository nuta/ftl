use ftl::time::WallTime;
use ftl::time::WallTimeExt;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::errno::Errno;
use crate::types::sys::time::time_t;
use crate::user::UserPtr;

pub fn sys_time(_current: &Thread, tloc: UserPtr<time_t>) -> Result<SyscallResult, Errno> {
    let secs = (WallTime::now().as_nanos() / 1_000_000_000) as time_t;
    if !tloc.is_null() {
        tloc.write(&secs)?;
    }

    Ok(SyscallResult::Done(secs))
}
