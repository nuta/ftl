use alloc::vec::Vec;

use ftl_types::error::ErrorCode;
use ftl_types::thread::SyscallRegs;
use ftl_types::time::MonoTime;
use ftl_types::time::WallTime;
use ftl_utils::reserve_slot::ReserveSlot;
use ftl_utils::spinlock::SpinLock;

use crate::address::UAddr;
use crate::address::USlice;
use crate::arch;
use crate::poll::Poll;
use crate::scheduler::SCHEDULER;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;

pub static GLOBAL_TIMER: SpinLock<Timer> = SpinLock::new(Timer::new());

struct Entry {
    thread: SharedRef<Thread>,
    deadline: MonoTime,
    poll: SharedRef<Poll>,
}

pub struct Timer {
    entries: Vec<Entry>,
}

impl Timer {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn add_poll_timeout(
        &mut self,
        thread: SharedRef<Thread>,
        deadline: MonoTime,
        poll: SharedRef<Poll>,
    ) -> Result<(), ErrorCode> {
        self.entries
            .reserve_slot()
            .map_err(|_| ErrorCode::OutOfMemory)?
            .push(Entry {
                deadline,
                thread,
                poll,
            });

        arm(deadline);
        Ok(())
    }

    pub fn cancel(&mut self, thread: &SharedRef<Thread>) {
        self.entries
            .retain(|entry| !SharedRef::eq(&entry.thread, thread));
    }

    pub fn wake_expired(&mut self, now: MonoTime) {
        // TODO: Avoid scanning the entire entries.
        self.entries.retain(|entry| {
            if now.duration_since(entry.deadline).is_none() {
                // The deadline has not been reached yet.
                arm(entry.deadline);
                return true;
            }

            // Wake up the thread and remove it from the waiters list.
            entry.poll.cancel(&entry.thread);
            SCHEDULER.push_back(entry.thread.clone());
            false
        });
    }
}

pub fn arm(deadline: MonoTime) {
    let cpuvar = arch::get_cpuvar();

    if let Some(armed_at) = cpuvar.timer_armed_at.get()
        && deadline.duration_since(armed_at).is_some()
    {
        // The timer will fire the deadline.
        return;
    }

    arch::timer_set(deadline);
    cpuvar.timer_armed_at.set(Some(deadline));
}

pub fn handle_interrupt(now: MonoTime) {
    arch::get_cpuvar().timer_armed_at.set(None);
    GLOBAL_TIMER.lock().wake_expired(now);
}

pub fn sys_monotime_read(
    _current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let now = crate::arch::monotime_read();
    let output = USlice::new(UAddr::new(ctx.a0), size_of::<MonoTime>())?;
    output.write(now)?;
    Ok(SyscallOutput::Done(0))
}

pub fn sys_walltime_read(
    _current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let now = crate::arch::walltime_read();
    let output = USlice::new(UAddr::new(ctx.a0), size_of::<WallTime>())?;
    output.write(now)?;
    Ok(SyscallOutput::Done(0))
}
