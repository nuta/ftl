use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::sync::Weak;
use core::cmp::min;
use core::ptr;

use ftl::mutex::Mutex;
use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl_arrayvec::ArrayVec;
use ftl_types::time::Duration;
use ftl_utils::fxhash::FxHashMap;

use crate::open_file::CloseListener;
use crate::open_file::OpenFile;
use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::epoll::EPOLLET;
use crate::types::sys::epoll::EPOLLONESHOT;
use crate::types::sys::epoll::EpollEvent;
use crate::types::sys::poll::POLLERR;
use crate::types::sys::poll::POLLHUP;
use crate::types::sys::poll::POLLIN;
use crate::vfs::ANON_FS;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::wait_queue::WaitListener;
use crate::wait_queue::WaitQueue;

struct Watch {
    fd: c_int,
    file: Weak<OpenFile>,
    event: Mutex<EpollEvent>,
    inner: Weak<Inner>,
}

impl Watch {
    fn poll(&self) -> Result<Option<EpollEvent>, Errno> {
        let Some(file) = self.file.upgrade() else {
            // The file has been closed. Remove this watch.
            self.detach();
            return Ok(None);
        };

        let event = *self.event.lock();
        let latest = file.poll()?;
        let revents = (latest as u32) & event.events;
        if revents == 0 {
            return Ok(None);
        }

        Ok(Some(EpollEvent {
            events: revents,
            data: event.data,
        }))
    }

    fn detach(&self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.detach(self.fd);
        }
    }
}

impl WaitListener for Watch {
    fn notify(&self, events: Option<c_short>) {
        if let Some(events) = events {
            let interests = self.event.lock().events;
            if (events as u32) & interests == 0 {
                return;
            }
        }

        if let Some(epoll) = self.inner.upgrade() {
            epoll.mark_ready(self.fd);
        }
    }
}

impl CloseListener for Watch {
    fn on_close(&self) {
        self.detach();
    }
}

struct Mutable {
    watches: FxHashMap<c_int, Arc<Watch>>,
    ready_fds: VecDeque<c_int>,
}

struct Inner {
    mutable: Mutex<Mutable>,
    wait_queue: WaitQueue,
}

impl Inner {
    /// Marks the given file descriptor as ready.
    fn mark_ready(&self, fd: c_int) {
        let mut mutable = self.mutable.lock();
        if !mutable.ready_fds.contains(&fd) {
            mutable.ready_fds.push_back(fd);
        }
        drop(mutable);

        self.wait_queue.notify(None);
    }

    fn detach(&self, fd: c_int) {
        self.mutable.lock().watches.remove(&fd);
    }

    /// Polls the watch and marks it ready only if it matches the interest mask.
    fn mark_changed(&self, watch: &Watch) -> Result<(), Errno> {
        let events = watch.poll()?;
        if events.is_some() {
            self.mark_ready(watch.fd);
        }

        Ok(())
    }

    /// Checks if a cycle would be created if `watcher` watched `self`.
    fn would_create_cycle(&self, watcher: &Inner) -> bool {
        if ptr::eq(self, watcher) {
            // Epoll must not watch itself.
            return true;
        }

        // Check if we already watch `watcher`, directly or indirectly.
        let watches = self.mutable.lock().watches.clone();
        for watch in watches.values() {
            let Some(file) = watch.file.upgrade() else {
                continue;
            };

            let Some(epoll) = file.as_epoll() else {
                continue;
            };

            if epoll.inner.would_create_cycle(watcher) {
                return true;
            }
        }

        false
    }

    /// Takes up to `max_events` watches from the ready list.
    fn take_ready(&self, max_events: usize) -> ArrayVec<Arc<Watch>, 64> {
        let mut mutable = self.mutable.lock();
        let mut ready = ArrayVec::new();
        while ready.len() < max_events {
            let Some(fd) = mutable.ready_fds.pop_front() else {
                break;
            };

            let Some(watch) = mutable.watches.get(&fd) else {
                // The file has notifies us, but we no longer watch it anymore.
                continue;
            };

            if ready.try_push(watch.clone()).is_err() {
                break;
            }
        }

        ready
    }

    fn drain(
        &self,
        events: &mut ArrayVec<EpollEvent, 64>,
        max_events: usize,
    ) -> Result<(), Errno> {
        let max_events = min(max_events, 64);

        // Exit early once we have events to return. Otherwise, we might return
        // the same file twice.
        while events.is_empty() {
            let ready = self.take_ready(max_events);
            if ready.is_empty() {
                break;
            }

            let mut still_ready_fds = ArrayVec::<c_int, 64>::new();
            for watch in &ready {
                let Ok(event) = watch.poll() else {
                    // It failed to check the readiness of the file.
                    continue;
                };

                let Some(event) = event else {
                    // No interesting events.
                    continue;
                };

                // In edge-triggered mode (EPOLLET), skip checking the same fd
                // again.
                let mut watched = watch.event.lock();
                if watched.events & EPOLLONESHOT != 0 {
                    watched.events = 0;
                } else if watched.events & EPOLLET == 0 {
                    let _ = still_ready_fds.try_push(watch.fd);
                }
                drop(watched);

                if events.try_push(event).is_err() {
                    break;
                }
            }

            let mut mutable = self.mutable.lock();
            for fd in &still_ready_fds {
                if !mutable.ready_fds.contains(fd) {
                    mutable.ready_fds.push_back(*fd);
                }
            }
        }

        Ok(())
    }
}

pub struct Epoll {
    inner: Arc<Inner>,
}

impl Epoll {
    pub fn new() -> Result<Self, Errno> {
        Ok(Self {
            inner: Arc::new(Inner {
                mutable: Mutex::new(Mutable {
                    watches: FxHashMap::new(),
                    ready_fds: VecDeque::new(),
                }),
                wait_queue: WaitQueue::new()?,
            }),
        })
    }

    pub fn add(&self, fd: c_int, mut event: EpollEvent, file: Arc<OpenFile>) -> Result<(), Errno> {
        // Prevent circular dependencies between epolls.
        if let Some(epoll) = file.as_epoll()
            && epoll.inner.would_create_cycle(&self.inner)
        {
            return Err(Errno::ELOOP);
        }

        event.events |= POLLERR as u32 | POLLHUP as u32;
        let watch = Arc::new(Watch {
            fd,
            file: Arc::downgrade(&file),
            event: Mutex::new(event),
            inner: Arc::downgrade(&self.inner),
        });

        {
            let mut mutable = self.inner.mutable.lock();
            if mutable.watches.contains_key(&fd) {
                return Err(Errno::EEXIST);
            }

            mutable.watches.insert(fd, watch.clone());
        }

        // Notify the watch when the file is closed.
        file.add_close_listener(Arc::downgrade(&watch) as Weak<dyn CloseListener>);

        // Register this to the target file.
        if let Some(wait_queue) = file.wait_queue() {
            let listener = Arc::downgrade(&watch);
            wait_queue.add_listener(listener);
        }

        self.inner.mark_changed(&watch)?;
        Ok(())
    }

    pub fn modify(&self, fd: c_int, mut event: EpollEvent) -> Result<(), Errno> {
        event.events |= POLLERR as u32 | POLLHUP as u32;
        let watch = {
            let mutable = self.inner.mutable.lock();
            mutable.watches.get(&fd).cloned()
        };

        let watch = watch.ok_or(Errno::ENOENT)?;
        *watch.event.lock() = event;

        self.inner.mark_changed(&watch)?;
        Ok(())
    }

    pub fn delete(&self, fd: c_int) -> Result<(), Errno> {
        let mut mutable = self.inner.mutable.lock();
        mutable.watches.remove(&fd).ok_or(Errno::ENOENT)?;
        Ok(())
    }

    pub fn wait(
        &self,
        ctx: Context<'_>,
        events: &mut ArrayVec<EpollEvent, 64>,
        max_events: usize,
        timeout: c_int,
    ) -> Result<(), Errno> {
        let deadline = if let Ok(timeout) = timeout.try_into() {
            let duration = Duration::from_millis(timeout);
            Some(MonoTime::now() + duration)
        } else {
            None
        };

        let sleep_guard = ctx.guard(&self.inner.wait_queue);
        loop {
            self.inner.drain(events, max_events)?;
            if !events.is_empty() {
                // Found some ready events.

                // Unsubscribe first so that notify_all below won't notify ourself.
                drop(sleep_guard);

                // Concurrent readers may want to read the fds that we've
                // temporarily popped. Notify them to re-check the readiness.
                self.inner.wait_queue.notify(None);

                return Ok(());
            }

            if timeout == 0 {
                return Ok(());
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            if let Some(deadline) = deadline {
                if sleep_guard.wait_until(deadline)? {
                    // The deadline was reached.
                    return Ok(());
                }
            } else {
                sleep_guard.wait()?;
            }
        }
    }
}

impl FileLike for Epoll {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn poll(&self) -> Result<c_short, Errno> {
        // Check if there are any ready fds.
        let ready_fds = self.inner.mutable.lock().ready_fds.clone();
        for fd in ready_fds {
            let watch = {
                let mutable = self.inner.mutable.lock();
                mutable.watches.get(&fd).cloned()
            };

            let Some(watch) = watch else {
                continue;
            };

            if let Ok(Some(_)) = watch.poll() {
                // This fd is still ready. Report this epoll as ready.
                return Ok(POLLIN);
            }
        }

        // No ready fds in this epoll.
        Ok(0)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.inner.wait_queue)
    }

    fn as_epoll(&self) -> Option<&Epoll> {
        Some(self)
    }
}
