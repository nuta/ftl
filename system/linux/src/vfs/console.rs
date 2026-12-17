use alloc::vec::Vec;

use ftl::mutex::Mutex;
use ftl::poll::Poll;
use ftl_types::error::ErrorCode;

use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DEV_FS;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::wait_queue::WaitQueue;

const WRITE_CHUNK_SIZE: usize = 256;

pub struct Console {
    device: ftl::console::Console,
    pending: Mutex<Vec<u8>>,
    wait_queue: WaitQueue,
}

impl Console {
    pub fn new(device: ftl::console::Console) -> Result<Self, Errno> {
        Ok(Self {
            device,
            pending: Mutex::new(Vec::new()),
            wait_queue: WaitQueue::new()?,
        })
    }

    pub fn subscribe(&self, poll: &Poll, cookie: usize) -> Result<(), ErrorCode> {
        self.device.subscribe(poll, cookie)
    }

    pub fn handle_rx(&self) {
        let mut tmp = [0; 64];
        loop {
            // TODO: Read into self.pending directly.
            match self.device.read(&mut tmp) {
                Ok(0) | Err(ErrorCode::Empty) => break,
                Ok(n) => {
                    self.pending.lock().extend_from_slice(&tmp[..n]);
                    self.wait_queue.notify(Some(POLLIN));
                }
                Err(_) => break,
            }
        }
    }
}

impl FileLike for Console {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        if buf.is_empty() {
            return Ok(0);
        }

        let sleep_guard = ctx.guard(&self.wait_queue);
        let mut pending = loop {
            let pending = self.pending.lock();
            if !pending.is_empty() {
                break pending;
            }

            drop(pending);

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
        };

        let n = buf.write(&pending)?;
        pending.drain(..n);
        return Ok(n);
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let mut chunk = [0; WRITE_CHUNK_SIZE];
        let mut n = 0;
        while !buf.is_empty() {
            let chunk_len = buf.read(&mut chunk)?;
            let mut written = 0;
            while written < chunk_len {
                match ftl::console::write(&chunk[written..chunk_len]) {
                    Ok(0) => {
                        // The device is full.
                        return Ok(n + written);
                    }
                    Ok(len) => {
                        written += len;
                    }
                    Err(error) if n + written == 0 => return Err(error.into()),
                    Err(_) => {
                        // The write failed, but some bytes were written
                        // successfully in previous writes. Report it.
                        return Ok(n + written);
                    }
                }
            }

            n += chunk_len;
        }

        Ok(n)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        let mut status = POLLOUT;
        if !self.pending.lock().is_empty() {
            status |= POLLIN;
        }

        Ok(status)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.wait_queue)
    }
}
