use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::resource::RUsage;
use crate::user::UserPtr;

pub fn sys_getrusage(
    _current: &Thread,
    _who: c_int,
    usage: UserPtr<RUsage>,
) -> Result<SyscallResult, Errno> {
    // FIXME: Return actual values.
    usage.write(&RUsage::default())?;
    Ok(SyscallResult::Done(0))
}
