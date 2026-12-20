use alloc::collections::vec_deque::VecDeque;

use ftl_types::error::ErrorCode;
use ftl_types::time::Duration;
use ftl_types::time::MonoTime;
use ftl_utils::spinlock::SpinLock;

use crate::arch;
use crate::cpuvar::CpuSet;
use crate::quota::CpuTimeQuota;
use crate::shared_ref::SharedRef;
use crate::thread::Thread;
use crate::timer;

pub static SCHEDULER: Scheduler = Scheduler::new();

/// The max duration that a thread can use a CPU continuously.
///
/// If the thread exceeds this duration, it will be preempted, and the
/// scheduler will switch to another thread.
const MAX_SLICE: Duration = Duration::from_millis(5);

/// The minimum running time of the current thread before it is preempted.
const MIN_SLICE: Duration = Duration::from_millis(1);

struct Mutable {
    run_queue: VecDeque<SharedRef<Thread>>,
    /// The number of threads in this system.
    num_threads: usize,
    idle_cpus: CpuSet,
}

pub struct Scheduler {
    mutable: SpinLock<Mutable>,
}

impl Scheduler {
    const fn new() -> Self {
        Self {
            mutable: SpinLock::new(Mutable {
                run_queue: VecDeque::new(),
                num_threads: 0,
                idle_cpus: CpuSet::empty(),
            }),
        }
    }

    pub fn reserve_capacity(&self) -> Result<(), ErrorCode> {
        let mut mutable = self.mutable.lock();

        mutable.num_threads += 1;
        if mutable.run_queue.capacity() < mutable.num_threads {
            // The runqueue is not large enough, allocate additional capacity.
            let additional = mutable.num_threads - mutable.run_queue.len();
            if mutable.run_queue.try_reserve(additional).is_err() {
                mutable.num_threads -= 1;
                return Err(ErrorCode::OutOfMemory);
            }
        }

        Ok(())
    }

    pub fn release_capacity(&self) {
        let mut mutable = self.mutable.lock();
        debug_assert!(mutable.num_threads > 0);
        mutable.num_threads -= 1;
    }

    pub fn cancel(&self, thread: &SharedRef<Thread>) {
        self.mutable
            .lock()
            .run_queue
            .retain(|queued| !SharedRef::eq(queued, thread));
    }

    /// Picks the next thread to run.
    pub fn pop(&self, now: MonoTime) -> Option<SharedRef<Thread>> {
        let cpu_id = arch::get_cpuvar().cpu_id;
        let mut m = self.mutable.lock();

        // Iterate over the queue and find the first truely runnable one.
        for i in 0..m.run_queue.len() {
            let thread = &m.run_queue[i];
            if !thread.quota().is_exhausted::<CpuTimeQuota>(now) {
                m.idle_cpus.remove(cpu_id);
                return m.run_queue.remove(i);
            }
        }

        // All queued threads have exhausted their quotas. Recheck later.
        if !m.run_queue.is_empty() {
            timer::arm(now + MAX_SLICE);
        }

        m.idle_cpus.insert(cpu_id);
        None
    }

    /// Pushes a runnable thread to the runqueue.
    pub fn push_back(&self, thread: SharedRef<Thread>) {
        let mut m = self.mutable.lock();
        debug_assert!(m.run_queue.len() < m.num_threads);

        let was_empty = m.run_queue.is_empty();
        m.run_queue.push_back(thread);

        // If this CPU is idle (i.e. handling an interrupt in the idle loop),
        // it will run this thread soon anyway. Don't wake up another CPU.
        let cpuvar = arch::get_cpuvar();
        if was_empty && m.idle_cpus.contains(cpuvar.cpu_id) {
            return;
        }

        // Wakes up an idle CPU to run the thread.
        let Some(cpu_id) = m.idle_cpus.pop_except(cpuvar.cpu_id) else {
            // No other CPUs are idle. Preempt the current thread on this CPU,
            // if it has been running for a while.
            let now = arch::monotime_read();
            let started_at = cpuvar.slice_started_at.get();
            if let Some(elapsed) = now.duration_since(started_at)
                && elapsed >= MIN_SLICE
            {
                cpuvar.need_reschedule.set(true);
            }

            return;
        };

        // Send an IPI to the idle CPU. Release the lock first so that it can
        // acquire the lock immediately.
        drop(m);
        arch::cpu_kick(cpu_id);
    }
}

/// Why context switching (`return_to_user`) happens.
pub enum Resched {
    /// The first context switch in this CPU.
    Init,
    /// The current thread can continue running. The kernel preempts it if
    /// its time slice has expired.
    Runnable,
    /// The current thread is now blocked.
    Block,
}

/// What the arch should run next.
pub enum Dispatch {
    /// Switch to this thread.
    Thread(SharedRef<Thread>),
    /// Enter the idle loop and wait for interrupts.
    Idle,
}

/// Schedules the next thread to run.
#[inline(always)]
pub fn schedule(resched: Resched) -> Dispatch {
    let cpuvar = arch::get_cpuvar();
    let current = &cpuvar.current_thread;

    let now = arch::monotime_read();
    let mut continue_current = None;
    if !matches!(resched, Resched::Init) {
        let thread = current.thread();
        let switched_at = cpuvar.switched_at.get();

        // SAFETY: `switched_at` was set by this CPU before entering the
        //         thread.
        let elapsed = now.duration_since(switched_at).unwrap();

        // Charge the CPU time.
        thread.quota().charge_periodic::<CpuTimeQuota>(now, elapsed);

        // The thread might have been terminated by a different CPU. Check
        // the latest state.
        if matches!(resched, Resched::Runnable) && thread.is_runnable() {
            let slice_used = now.duration_since(cpuvar.slice_started_at.get()).unwrap();
            if !cpuvar.need_reschedule.get()
                && slice_used < MAX_SLICE
                && !thread.quota().is_exhausted::<CpuTimeQuota>(now)
            {
                // The current thread still has time left in its time slice.
                continue_current = Some(thread);
            } else {
                // We need to context switch to another thread. Save the
                // current FPU state.
                thread.save_fpu();

                SCHEDULER.push_back(thread);
            }
        }
    }

    // Find the next thread to switch to.
    let next = if let Some(thread) = continue_current.take() {
        thread
    } else {
        loop {
            let Some(thread) = SCHEDULER.pop(now) else {
                // No threads to run. Enter the idle loop.
                return Dispatch::Idle;
            };

            // Try resuming the thread if it is blocked.
            thread.try_wake();

            // The thread can be blocked while in the runqueue. Make sure it
            // is still runnable.
            if thread.is_runnable() {
                thread.restore_fpu();
                cpuvar.slice_started_at.set(now);
                break thread;
            }
        }
    };

    // Set the timer to preempt the thread.
    timer::arm(cpuvar.slice_started_at.get() + MAX_SLICE);

    cpuvar.switched_at.set(now);
    cpuvar.need_reschedule.set(false);
    Dispatch::Thread(next)
}
