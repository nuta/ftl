use alloc::sync::Arc;

use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::time::WallTime;
use ftl::time::WallTimeExt;
use ftl::trace;
use ftl_types::time::Duration;

use super::SyscallResult;
use crate::thread::Thread;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::errno::Errno;
use crate::types::sys::futex::FUTEX_BITSET_MATCH_ANY;
use crate::types::sys::futex::FUTEX_CLOCK_REALTIME;
use crate::types::sys::futex::FUTEX_CMP_REQUEUE;
use crate::types::sys::futex::FUTEX_PRIVATE_FLAG;
use crate::types::sys::futex::FUTEX_REQUEUE;
use crate::types::sys::futex::FUTEX_WAIT;
use crate::types::sys::futex::FUTEX_WAIT_BITSET;
use crate::types::sys::futex::FUTEX_WAKE;
use crate::types::sys::futex::FUTEX_WAKE_BITSET;
use crate::types::sys::time::TimeSpec;
use crate::user::UserPtr;
use crate::vfs::Context;

const FUTEX_OP_FLAGS: c_int = FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME;

pub fn sys_futex(
    current: &Thread,
    uaddr: UserPtr<u32>,
    op: c_int,
    val: u32,
    timeout: UserPtr<TimeSpec>,
    uaddr2: UserPtr<u32>,
    val3: u32,
) -> Result<SyscallResult, Errno> {
    if uaddr.is_null() {
        return Err(Errno::EFAULT);
    }

    // The address must be aligned to 4 bytes.
    if !uaddr.is_aligned() {
        return Err(Errno::EINVAL);
    }

    let cmd = op & !FUTEX_OP_FLAGS;
    let bitset = if cmd == FUTEX_WAIT_BITSET || cmd == FUTEX_WAKE_BITSET {
        val3
    } else {
        FUTEX_BITSET_MATCH_ANY
    };

    if bitset == 0 {
        // The bitset must be non-zero.
        return Err(Errno::EINVAL);
    }

    let process = current.process();
    let (futexes, key) = current.vm().futex_at(uaddr.addr());
    match cmd {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            let deadline = if timeout.is_null() {
                None
            } else {
                let ts = timeout.read()?;
                let ns = ts.to_nanos().ok_or(Errno::EINVAL)?;

                let realtime = op & FUTEX_CLOCK_REALTIME != 0;
                let absolute = cmd == FUTEX_WAIT_BITSET;
                let now = MonoTime::now();
                let deadline = if absolute {
                    if realtime {
                        // Realtime clock.
                        let duration_ns = ns.saturating_sub(WallTime::now().as_nanos());
                        now + Duration::from_nanos(duration_ns)
                    } else {
                        // Monotonic clock.
                        MonoTime::from_nanos(ns)
                    }
                } else {
                    // Relative time.
                    now + Duration::from_nanos(ns)
                };

                Some(deadline)
            };

            let ctx = Context::from_thread(current, &process);
            futexes.wait(ctx, key, uaddr, val, deadline, bitset)?;
            Ok(SyscallResult::Done(0))
        }
        FUTEX_WAKE | FUTEX_WAKE_BITSET => {
            let count = futexes.wake(key, val as usize, bitset)?;
            Ok(SyscallResult::Done(count as c_long))
        }
        FUTEX_REQUEUE | FUTEX_CMP_REQUEUE => {
            if uaddr2.is_null() {
                return Err(Errno::EFAULT);
            }

            if !uaddr2.is_aligned() {
                return Err(Errno::EINVAL);
            }

            let expected = if cmd == FUTEX_CMP_REQUEUE {
                Some(val3)
            } else {
                None
            };

            let (new_futexes, new_key) = current.vm().futex_at(uaddr2.addr());
            if !Arc::ptr_eq(&futexes, &new_futexes) {
                // TODO: Support moving waiters to another memory region.
                return Err(Errno::EINVAL);
            }

            let requeue_count = timeout.addr();
            let count =
                futexes.requeue(key, uaddr, new_key, val as usize, requeue_count, expected)?;
            Ok(SyscallResult::Done(count as c_long))
        }
        _ => {
            trace!("futex: unsupported op {:#x}", op);
            Err(Errno::ENOSYS)
        }
    }
}
