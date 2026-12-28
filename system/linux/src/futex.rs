use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::mutex::Mutex;
use ftl_types::time::MonoTime;

use crate::types::errno::Errno;
use crate::types::sys::futex::FUTEX_BITSET_MATCH_ANY;
use crate::user::UserPtr;
use crate::vfs::Context;
use crate::wait_queue::SleepGuard;
use crate::wait_queue::WaitQueue;

struct Waiter {
    /// The address in `MapType::Private` (per-process futexes), or the offset
    /// in `MapType::Shared` (multi-process futexes).
    key: usize,
    bitset: u32,
    wq: Arc<WaitQueue>,
}

impl Waiter {
    pub fn matches(&self, key: usize, bitset: u32) -> bool {
        self.key == key && self.bitset & bitset != 0
    }
}

pub struct FutexTable {
    waiters: Mutex<Vec<Waiter>>,
}

impl FutexTable {
    pub fn new() -> Self {
        Self {
            waiters: Mutex::new(Vec::new()),
        }
    }

    pub fn wait(
        &self,
        ctx: Context,
        key: usize,
        uaddr: UserPtr<u32>,
        val: u32,
        deadline: Option<MonoTime>,
        bitset: u32,
    ) -> Result<(), Errno> {
        // Check the current value first, before allocating a wait queue.
        //
        // FIXME: Page fault if the address is not mapped, and keeps the
        //        lock held.
        let current = uaddr.read()?;
        if current != val {
            return Err(Errno::EAGAIN);
        }

        let wq = Arc::new(WaitQueue::new()?);
        let guard = ctx.guard(&wq);

        let mut waiters = self.waiters.lock();

        // Check the current value again.
        //
        // FIXME: Page fault if the address is not mapped, and keeps the
        //        lock held.
        let current = uaddr.read()?;
        if current != val {
            return Err(Errno::EAGAIN);
        }

        // Need to block. Enqueue the waiter.
        waiters.push(Waiter {
            key,
            bitset,
            wq: wq.clone(),
        });
        drop(waiters);

        loop {
            let result = if guard.is_subscribed() {
                // Block until woken up by wake/timeout/signal. Do not use "?"
                // here to remove waiter regardless of the result.
                sleep_on_wq(&guard, deadline)
            } else {
                // Subscribe to the wait queue, and continue to check if this
                // thread has already been woken up.
                guard.subscribe().map_err(Errno::from)
            };

            // Check if this thread has been woken up. If so, the our waiter
            // object does not exist in the queue anymore.
            let mut waiters = self.waiters.lock();
            let Some(index) = waiters.iter().position(|w| Arc::ptr_eq(&w.wq, &wq)) else {
                // The waiter is missing. This means it was removed by wake.
                return Ok(());
            };

            if let Err(errno) = result {
                // Woken up by timeout or signal.
                waiters.remove(index);
                return Err(errno);
            }
        }
    }

    pub fn wake(&self, key: usize, count: usize, bitset: u32) -> Result<usize, Errno> {
        // Find the waiters to wake up, up to `count`.
        let to_wake: Vec<Waiter> = self
            .waiters
            .lock()
            .extract_if(.., |w| w.matches(key, bitset))
            .take(count)
            .collect();

        for waiter in &to_wake {
            waiter.wq.notify(None);
        }

        Ok(to_wake.len())
    }

    pub fn requeue(
        &self,
        key: usize,
        uaddr: UserPtr<u32>,
        new_key: usize,
        wake_count: usize,
        requeue_count: usize,
        expected: Option<u32>,
    ) -> Result<usize, Errno> {
        let mut waiters = self.waiters.lock();

        // Check the current value while holding the lock.
        if let Some(expected) = expected {
            let current = uaddr.read()?;
            if current != expected {
                return Err(Errno::EAGAIN);
            }
        }

        // Remove up to wake_count waiters to wake them up.
        let to_wake: Vec<Waiter> = waiters
            .extract_if(.., |w| w.matches(key, FUTEX_BITSET_MATCH_ANY))
            .take(wake_count)
            .collect();

        // List up to requeue_count of the remaining waiters.
        let to_requeue = waiters
            .iter_mut()
            .filter(|w| w.matches(key, FUTEX_BITSET_MATCH_ANY))
            .take(requeue_count);

        // Move them to `new_key`.
        let mut requeued = 0;
        for waiter in to_requeue {
            waiter.key = new_key;
            requeued += 1;
        }

        // Release the lock before waking up the waiters.
        drop(waiters);

        // Wake up the waiters.
        for waiter in &to_wake {
            waiter.wq.notify(None);
        }

        Ok(to_wake.len() + requeued)
    }
}

fn sleep_on_wq(guard: &SleepGuard<'_>, deadline: Option<MonoTime>) -> Result<(), Errno> {
    if guard.is_interrupted() {
        return Err(Errno::EINTR);
    }

    match deadline {
        Some(deadline) => {
            if guard.wait_until(deadline)? {
                return Err(Errno::ETIMEDOUT);
            }
        }
        None => guard.wait()?,
    }

    Ok(())
}
