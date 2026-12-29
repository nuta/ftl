use alloc::sync::Arc;
use alloc::sync::Weak;
use alloc::vec::Vec;
use core::cell::OnceCell;

use ftl::mutex::Mutex;
use ftl::poll::Poll;
use ftl::warn;
use ftl_types::error::ErrorCode;
use ftl_types::time::MonoTime;

use crate::process::Process;
use crate::thread::Thread;
use crate::types::c_short;

const WAKE_COOKIE: usize = 0;

pub trait WaitListener: Send + Sync {
    fn notify(&self, events: Option<c_short>);
}

fn poll_wait_until(poll: &Poll, deadline: MonoTime) -> Result<bool, ErrorCode> {
    match poll.wait_until(deadline) {
        Ok(_) => Ok(false),
        Err(ErrorCode::TimedOut) => Ok(true),
        Err(err) => Err(err),
    }
}

pub struct WaitSet<'a> {
    poll: Arc<Poll>,
    queues: Vec<&'a WaitQueue>,
}

impl<'a> WaitSet<'a> {
    pub fn new(current: &Thread) -> Self {
        Self::with_poll(current.sleep_poll().clone())
    }

    fn with_poll(poll: Arc<Poll>) -> Self {
        Self {
            poll,
            queues: Vec::new(),
        }
    }

    pub fn subscribe(&mut self, wq: &'a WaitQueue) {
        wq.wait_sets.lock().push(self.poll.clone());
        self.queues.push(wq);
    }

    pub fn wait(&self) -> Result<(), ErrorCode> {
        self.poll.wait()?;
        Ok(())
    }

    pub fn wait_until(&self, deadline: MonoTime) -> Result<bool, ErrorCode> {
        poll_wait_until(&self.poll, deadline)
    }
}

impl Drop for WaitSet<'_> {
    fn drop(&mut self) {
        for wq in &self.queues {
            let mut polls = wq.wait_sets.lock();
            if let Some(index) = polls
                .iter()
                .position(|other| Arc::ptr_eq(other, &self.poll))
            {
                polls.swap_remove(index);
            }
        }
    }
}

pub struct WaitQueue {
    wait_sets: Mutex<Vec<Arc<Poll>>>,
    listeners: Mutex<Vec<Weak<dyn WaitListener>>>,
}

impl WaitQueue {
    pub const fn new() -> Self {
        Self {
            wait_sets: Mutex::new(Vec::new()),
            listeners: Mutex::new(Vec::new()),
        }
    }

    pub fn add_listener(&self, listener: Weak<dyn WaitListener>) {
        let mut listeners = self.listeners.lock();
        listeners.push(listener);
    }

    /// Wakes up all waiters on this queue.
    ///
    /// `events` is a `POLL*` bitmask of events that occurred. Specify `None`
    /// to wake up all waiters regardless of their interests.
    pub fn notify(&self, events: Option<c_short>) {
        if let Err(error) = self.do_notify(events) {
            // poll_notify may fail on OOM, but callers wouldn't recover
            // gracefully, and would just log and ignore the error.
            warn!("failed to notify wait queue: {:?}", error);
        }
    }

    fn do_notify(&self, events: Option<c_short>) -> Result<(), ErrorCode> {
        // Notify threads that are waiting on this queue. Clone the list to
        // avoid holding the lock while notifying. Woken threads will acquire
        // the same lock.
        let polls = self.wait_sets.lock().clone();
        for poll in &polls {
            poll.notify(WAKE_COOKIE)?;
        }

        // Get the list of listeners that are still alive.
        let listeners = {
            let mut listeners = self.listeners.lock();
            listeners.retain(|listener| listener.strong_count() > 0);
            listeners.clone()
        };

        // Notify the listeners.
        for listener in &listeners {
            if let Some(listener) = listener.upgrade() {
                listener.notify(events);
            }
        }

        Ok(())
    }
}

pub enum SleepGuard<'a> {
    Uninterruptible {
        wq: &'a WaitQueue,
        set: OnceCell<WaitSet<'a>>,
    },
    Interruptible {
        wq: &'a WaitQueue,
        thread: &'a Thread,
        process: &'a Process,
        set: OnceCell<WaitSet<'a>>,
    },
}

impl SleepGuard<'_> {
    pub fn is_interrupted(&self) -> bool {
        match self {
            SleepGuard::Uninterruptible { .. } => false,
            SleepGuard::Interruptible { thread, .. } => thread.is_interrupted(),
        }
    }

    pub fn is_subscribed(&self) -> bool {
        match self {
            SleepGuard::Uninterruptible { set, .. } => set.get().is_some(),
            SleepGuard::Interruptible { set, .. } => set.get().is_some(),
        }
    }

    pub fn subscribe(&self) -> Result<(), ErrorCode> {
        match self {
            SleepGuard::Uninterruptible { wq, set } => {
                let poll = Arc::new(Poll::create()?);
                let mut new_set = WaitSet::with_poll(poll);
                new_set.subscribe(wq);
                if set.set(new_set).is_err() {
                    unreachable!();
                }
            }
            SleepGuard::Interruptible {
                wq,
                thread,
                process,
                set,
            } => {
                // Wait for both the wait queue and the signal.
                let mut new_set = WaitSet::new(thread);
                new_set.subscribe(wq);
                new_set.subscribe(process.signal_wait_queue());
                if set.set(new_set).is_err() {
                    unreachable!();
                }
            }
        }

        Ok(())
    }

    fn poll(&self) -> &Poll {
        match self {
            SleepGuard::Uninterruptible { set, .. } => {
                &set.get().expect("wait before subscribe").poll
            }
            SleepGuard::Interruptible { set, .. } => {
                &set.get().expect("wait before subscribe").poll
            }
        }
    }

    pub fn wait(&self) -> Result<(), ErrorCode> {
        self.poll().wait()?;
        Ok(())
    }

    pub fn wait_until(&self, deadline: MonoTime) -> Result<bool, ErrorCode> {
        poll_wait_until(self.poll(), deadline)
    }
}
