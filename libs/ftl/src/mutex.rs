use core::hint;

use ftl_utils::spinlock::SpinLock;
use ftl_utils::spinlock::SpinLockGuard;

use crate::thread::thread_yield;

const SPINS_BEFORE_YIELD: usize = 1000;

pub type MutexGuard<'a, T> = SpinLockGuard<'a, T>;

pub struct Mutex<T> {
    inner: SpinLock<T>,
}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            inner: SpinLock::new(value),
        }
    }

    #[track_caller]
    pub fn lock(&self) -> MutexGuard<'_, T> {
        if let Ok(guard) = self.inner.try_lock() {
            return guard;
        }

        self.lock_contended()
    }

    #[cold]
    #[inline(never)]
    #[track_caller]
    fn lock_contended(&self) -> MutexGuard<'_, T> {
        loop {
            for _ in 0..SPINS_BEFORE_YIELD {
                hint::spin_loop();

                if let Ok(guard) = self.inner.try_lock() {
                    return guard;
                }
            }

            thread_yield();
        }
    }
}
