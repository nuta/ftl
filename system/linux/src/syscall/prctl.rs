use super::SyscallResult;
use crate::signal::Signal;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::prctl::PR_GET_NAME;
use crate::types::sys::prctl::PR_SET_DUMPABLE;
use crate::types::sys::prctl::PR_SET_NAME;
use crate::types::sys::prctl::PR_SET_PDEATHSIG;
use crate::types::sys::sched::TASK_COMM_LEN;
use crate::user::UserCStr;
use crate::user::UserPtr;

pub fn sys_prctl(current: &Thread, option: c_int, arg2: c_ulong) -> Result<SyscallResult, Errno> {
    match option {
        PR_SET_NAME => {
            // -1 for the NUL terminator.
            let name = UserCStr::new(arg2).read_truncated(TASK_COMM_LEN - 1)?;
            current.set_name(&name);
            Ok(SyscallResult::Done(0))
        }
        PR_GET_NAME => {
            let buf = UserPtr::<[u8; TASK_COMM_LEN]>::new(arg2);
            buf.write(&current.name())?;
            Ok(SyscallResult::Done(0))
        }
        PR_SET_PDEATHSIG => {
            let Ok(number) = c_int::try_from(arg2) else {
                return Err(Errno::EINVAL);
            };

            let signal = match number {
                0 => None,
                _ => Some(Signal::from_raw(number)?),
            };

            current.process().set_parent_death_signal(signal);
            Ok(SyscallResult::Done(0))
        }
        // We don't support core dumps.
        PR_SET_DUMPABLE => Ok(SyscallResult::Done(0)),
        _ => Err(Errno::EINVAL),
    }
}
