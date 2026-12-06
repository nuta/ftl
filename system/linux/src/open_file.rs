use alloc::sync::Arc;
use alloc::sync::Weak;
use alloc::vec::Vec;
use core::mem::offset_of;
use core::ops::Deref;
use core::ops::DerefMut;

use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;
use ftl_utils::alignment::align_up;

use crate::signal::Signal;
use crate::types::c_int;
use crate::types::dirent::DT_DIR;
use crate::types::dirent::DT_LNK;
use crate::types::dirent::DT_REG;
use crate::types::dirent::Dirent64;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::sys::fcntl::O_APPEND;
use crate::types::sys::fcntl::O_NONBLOCK;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::SockAddr;
use crate::types::unistd::SEEK_CUR;
use crate::types::unistd::SEEK_END;
use crate::types::unistd::SEEK_SET;
use crate::vfs::DirOffset;
use crate::vfs::FileLike;
use crate::vfs::FileLockHolder;
use crate::vfs::FileLockMode;
use crate::vfs::INode;
use crate::vfs::IoVecSlice;
use crate::wait_queue::Sleep;

enum PosLock<'a> {
    Seekable(MutexGuard<'a, usize>),
    Stream(usize),
}

impl Deref for PosLock<'_> {
    type Target = usize;

    fn deref(&self) -> &usize {
        match self {
            PosLock::Seekable(guard) => guard,
            PosLock::Stream(pos) => pos,
        }
    }
}

impl DerefMut for PosLock<'_> {
    fn deref_mut(&mut self) -> &mut usize {
        match self {
            PosLock::Seekable(guard) => guard,
            PosLock::Stream(pos) => pos,
        }
    }
}

pub trait CloseListener: Send + Sync {
    fn on_close(&self);
}

struct Mutable {
    flags: c_int,
    close_listeners: Vec<Weak<dyn CloseListener>>,
}

/// An opened file.
///
/// This is a simple wrapper that ensures that the underlying file is closed
/// when all `Arc<OpenFile>` are dropped.
pub struct OpenFile {
    file: Arc<dyn FileLike>,
    mutable: Mutex<Mutable>,
    pos: Mutex<usize>,
    flock_holder: FileLockHolder,
}

impl OpenFile {
    pub(crate) fn new(file: Arc<dyn FileLike>, flags: c_int) -> Self {
        Self {
            file,
            mutable: Mutex::new(Mutable {
                flags,
                close_listeners: Vec::new(),
            }),
            pos: Mutex::new(0),
            flock_holder: FileLockHolder::new(),
        }
    }

    pub fn add_close_listener(&self, listener: Weak<dyn CloseListener>) {
        let mut mutable = self.mutable.lock();

        // Garbage collect dropped listeners first.
        mutable
            .close_listeners
            .retain(|listener| listener.strong_count() > 0);

        mutable.close_listeners.push(listener);
    }

    pub fn file(&self) -> &Arc<dyn FileLike> {
        &self.file
    }

    pub fn flags(&self) -> c_int {
        self.mutable.lock().flags
    }

    pub fn set_status_flags(&self, flags: c_int) -> Result<(), Errno> {
        let mut mutable = self.mutable.lock();
        if flags & O_NONBLOCK != 0 {
            mutable.flags |= O_NONBLOCK;
        } else {
            mutable.flags &= !O_NONBLOCK;
        }

        Ok(())
    }

    fn nonblocking(&self) -> bool {
        self.flags() & O_NONBLOCK != 0
    }

    fn lock_pos(&self) -> PosLock<'_> {
        if self.file.is_seekable() {
            PosLock::Seekable(self.pos.lock())
        } else {
            PosLock::Stream(0)
        }
    }

    fn append(&self) -> bool {
        self.flags() & O_APPEND != 0
    }

    pub fn read(&self, buf: &mut [u8], sleep: Sleep<'_>) -> Result<usize, Errno> {
        let mut pos = self.lock_pos();
        self.file.read(buf, &mut pos, self.nonblocking(), sleep)
    }

    pub fn pread(&self, buf: &mut [u8], offset: usize, sleep: Sleep<'_>) -> Result<usize, Errno> {
        if !self.file.is_seekable() {
            return Err(Errno::ESPIPE);
        }

        let mut pos = offset;
        self.file.read(buf, &mut pos, self.nonblocking(), sleep)
    }

    pub fn pwrite(&self, buf: &[u8], offset: usize, sleep: Sleep<'_>) -> Result<usize, Errno> {
        if !self.file.is_seekable() {
            return Err(Errno::ESPIPE);
        }

        let mut pos = offset;
        self.file
            .write(buf, &mut pos, false, self.nonblocking(), sleep)
    }

    pub fn readv(&self, iovecs: &IoVecSlice, sleep: Sleep<'_>) -> Result<usize, Errno> {
        let mut pos = self.lock_pos();
        self.file.readv(iovecs, &mut pos, self.nonblocking(), sleep)
    }

    pub fn do_write(&self, buf: &[u8], sleep: Sleep<'_>) -> Result<usize, Errno> {
        let mut pos = self.lock_pos();
        self.file
            .write(buf, &mut pos, self.append(), self.nonblocking(), sleep)
    }

    pub fn do_writev(&self, iovecs: &IoVecSlice, sleep: Sleep<'_>) -> Result<usize, Errno> {
        let mut pos = self.lock_pos();
        self.file
            .writev(iovecs, &mut pos, self.append(), self.nonblocking(), sleep)
    }

    pub fn write(&self, buf: &[u8], sleep: Sleep<'_>) -> Result<usize, Errno> {
        match self.do_write(buf, sleep) {
            Ok(n) => Ok(n),
            Err(Errno::EPIPE) => {
                // On EPIPE, trigger PIPE signal before returning the error.
                if let Sleep::Interruptible { thread, .. } = sleep {
                    let _ = thread.queue_signal(Signal::PIPE);
                }
                Err(Errno::EPIPE)
            }
            Err(error) => Err(error),
        }
    }

    pub fn writev(&self, iovecs: &IoVecSlice, sleep: Sleep<'_>) -> Result<usize, Errno> {
        match self.do_writev(iovecs, sleep) {
            Ok(n) => Ok(n),
            Err(Errno::EPIPE) => {
                // On EPIPE, trigger PIPE signal before returning the error.
                if let Sleep::Interruptible { thread, .. } = sleep {
                    let _ = thread.queue_signal(Signal::PIPE);
                }
                Err(Errno::EPIPE)
            }
            Err(error) => Err(error),
        }
    }

    pub fn seek(&self, offset: off_t, whence: c_int) -> Result<off_t, Errno> {
        let offset_isize = offset.try_into().map_err(|_| Errno::EINVAL)?;

        if !self.file.is_seekable() {
            return Err(Errno::ESPIPE);
        }

        let mut pos = self.pos.lock();
        let base = match whence {
            SEEK_SET => 0,
            SEEK_CUR => *pos,
            SEEK_END => self.file.size()?,
            _ => return Err(Errno::EINVAL),
        };

        let new_offset = base.checked_add_signed(offset_isize).ok_or(Errno::EINVAL)?;
        *pos = new_offset;
        // TODO: Is it possible to guarantee it is in [0, i64::MAX] in a type-safe way?
        let new_offset_i64 = new_offset.try_into().map_err(|_| Errno::EINVAL)?;
        Ok(new_offset_i64)
    }

    /// Writes directory entries (`struct dirent64`) to `buf`.
    pub fn getdents(&self, buf: &mut [u8]) -> Result<usize, Errno> {
        let mut pos = self.pos.lock();
        let mut written = 0;
        loop {
            let offset = DirOffset::new(*pos);
            let Some((entry, next_offset)) = self.file.readdir(offset)? else {
                break;
            };

            let name_offset = offset_of!(Dirent64, d_name);

            // Calculate the length of this entry.
            let reclen = align_up(name_offset + entry.name.len() + 1, align_of::<Dirent64>());

            // Do a range check, and get the slice for this entry.
            let Some(dirent) = buf.get_mut(written..written + reclen) else {
                break;
            };

            let header = Dirent64 {
                d_ino: *pos as u64 + 1,
                d_off: next_offset.as_usize() as i64,
                d_reclen: reclen as u16,
                d_type: match entry.inode {
                    INode::Dir(_) => DT_DIR,
                    INode::File(_) => DT_REG,
                    INode::Symlink(_) => DT_LNK,
                },
                d_name: [],
            };

            // Write the header.
            unsafe {
                dirent
                    .as_mut_ptr()
                    .cast::<Dirent64>()
                    .write_unaligned(header)
            };

            // Write the name string, which is next to the header.
            dirent[name_offset..][..entry.name.len()].copy_from_slice(&entry.name);
            // Write the null terminator.
            dirent[name_offset + entry.name.len()] = 0;

            written += reclen;
            *pos = next_offset.as_usize();
        }

        Ok(written)
    }

    pub fn recvmsg(
        &self,
        iovecs: &IoVecSlice,
        flags: c_int,
        sleep: Sleep<'_>,
    ) -> Result<(usize, SockAddr), Errno> {
        let nonblocking = self.nonblocking() || flags & MSG_DONTWAIT != 0;
        self.file.recvmsg(iovecs, flags, nonblocking, sleep)
    }

    pub fn sendmsg(
        &self,
        iovecs: &IoVecSlice,
        dest: Option<SockAddr>,
        flags: c_int,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let nonblocking = self.nonblocking() || flags & MSG_DONTWAIT != 0;
        self.file.sendmsg(iovecs, dest, flags, nonblocking, sleep)
    }

    pub fn connect(&self, addr: SockAddr, sleep: Sleep<'_>) -> Result<(), Errno> {
        self.file.connect(addr, self.nonblocking(), sleep)
    }

    pub fn accept(&self, sleep: Sleep<'_>) -> Result<Arc<dyn FileLike>, Errno> {
        self.file.accept(self.nonblocking(), sleep)
    }

    pub fn flock(
        &self,
        mode: FileLockMode,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<(), Errno> {
        self.file
            .flock(&self.flock_holder, mode, nonblocking, sleep)
    }

    pub fn funlock(&self) {
        self.file.funlock(&self.flock_holder);
    }
}

impl Deref for OpenFile {
    type Target = dyn FileLike;

    fn deref(&self) -> &Self::Target {
        self.file.as_ref()
    }
}

impl Drop for OpenFile {
    fn drop(&mut self) {
        self.funlock();

        let mut mutable = self.mutable.lock();

        // Notify all listeners.
        let listeners = core::mem::take(&mut mutable.close_listeners);
        for listener in listeners {
            if let Some(listener) = listener.upgrade() {
                listener.on_close();
            }
        }

        self.file.close();
    }
}
