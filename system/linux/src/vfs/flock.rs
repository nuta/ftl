use alloc::sync::Arc;

use ftl::mutex::Mutex;

use crate::types::errno::Errno;
use crate::wait_queue::Sleep;
use crate::wait_queue::WaitQueue;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileLockMode {
    Shared,
    Exclusive,
}

struct State {
    exclusive: bool,
    num_shared: usize,
    wait_queue: Option<Arc<WaitQueue>>,
}

impl State {
    /// Tries to acquire the lock. Returns if it is successfully locked.
    fn try_acquire(&mut self, mode: FileLockMode) -> bool {
        if self.exclusive {
            // It is already exclusively locked.
            return false;
        }

        match mode {
            FileLockMode::Shared => {
                self.num_shared += 1;
            }
            FileLockMode::Exclusive => {
                if self.num_shared > 0 {
                    return false;
                }

                self.exclusive = true;
            }
        }

        true
    }

    fn release(&mut self, mode: FileLockMode) {
        match mode {
            FileLockMode::Shared => {
                self.num_shared -= 1;
            }
            FileLockMode::Exclusive => {
                self.exclusive = false;
            }
        }
    }
}

pub struct FileLockHolder(Mutex<Option<FileLockMode>>);

impl FileLockHolder {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }
}

pub struct FileLock {
    state: Mutex<State>,
}

impl FileLock {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                exclusive: false,
                num_shared: 0,
                wait_queue: None,
            }),
        }
    }

    pub fn lock(
        &self,
        holder: &FileLockHolder,
        mode: FileLockMode,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<(), Errno> {
        let held_mode = *holder.0.lock();
        if held_mode == Some(mode) {
            // We already hold the lock in the same mode.
            return Ok(());
        }


        // Release the lock if the caller already holds in a different mode.
        self.unlock(holder);

        // Try locking, or sleep if it fails.
        let wait_queue = self.wait_queue()?;
        let sleep_guard = sleep.guard(&wait_queue);
        loop {
            if self.try_lock(holder, mode) {
                return Ok(());
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    pub fn unlock(&self, holder: &FileLockHolder) {
        let mut state = self.state.lock();
        let mut held = holder.0.lock();

        let Some(mode) = held.take() else {
            // Nothing to release.
            return;
        };

        // Release the lock.
        state.release(mode);

        // Release state locks before notifying other threads.
        let wait_queue = state.wait_queue.clone();
        drop(held);
        drop(state);

        // Notify lock waiters.
        if let Some(wait_queue) = wait_queue {
            wait_queue.notify(None);
        }
    }

    fn try_lock(&self, holder: &FileLockHolder, mode: FileLockMode) -> bool {
        let mut state = self.state.lock();
        let mut held = holder.0.lock();

        if let Some(held_mode) = *held {
            // Lock is already held by the caller, but return false if it is in
            // a different mode.
            return held_mode == mode;
        }

        if !state.try_acquire(mode) {
            return false;
        }

        *held = Some(mode);
        true
    }

    /// Returns the wait queue for this lock.
    fn wait_queue(&self) -> Result<Arc<WaitQueue>, Errno> {
        let mut state = self.state.lock();

        if let Some(wait_queue) = &state.wait_queue {
            // The wait queue is already created.
            return Ok(wait_queue.clone());
        }

        // Create a wait queue lazily.
        let wait_queue = Arc::new(WaitQueue::new()?);
        state.wait_queue = Some(wait_queue.clone());
        Ok(wait_queue)
    }
}
