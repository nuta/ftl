use alloc::sync::Arc;
use alloc::sync::Weak;
use alloc::vec::Vec;
use core::mem::size_of;
use core::ops::Deref;
use core::ops::DerefMut;

use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;
use ftl_utils::alignment::align_up;

use crate::signal::Signal;
use crate::types::c_int;
use crate::types::dirent::DIRENT_ALIGN;
use crate::types::dirent::DT_DIR;
use crate::types::dirent::DT_LNK;
use crate::types::dirent::DT_REG;
use crate::types::dirent::DirentHeader;
use crate::types::errno::Errno;
use crate::types::off_t;
use crate::types::sys::fcntl::O_ACCMODE;
use crate::types::sys::fcntl::O_APPEND;
use crate::types::sys::fcntl::O_NONBLOCK;
use crate::types::sys::fcntl::O_RDONLY;
use crate::types::sys::fcntl::O_RDWR;
use crate::types::sys::fcntl::O_WRONLY;
use crate::types::sys::socket::MSG_DONTWAIT;
use crate::types::sys::socket::MSG_NOSIGNAL;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::uio::RWF_APPEND;
use crate::types::sys::uio::RWF_DSYNC;
use crate::types::sys::uio::RWF_HIPRI;
use crate::types::sys::uio::RWF_NOAPPEND;
use crate::types::sys::uio::RWF_NOWAIT;
use crate::types::sys::uio::RWF_SYNC;
use crate::types::unistd::SEEK_CUR;
use crate::types::unistd::SEEK_END;
use crate::types::unistd::SEEK_SET;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DirOffset;
use crate::vfs::FileLike;
use crate::vfs::FileLockHolder;
use crate::vfs::FileLockMode;
use crate::vfs::INode;
use crate::vfs::RecvFlags;
use crate::vfs::RecvLen;

/// The flags that `F_SETFL` can change.
const STATUS_FLAGS: c_int = O_APPEND | O_NONBLOCK;

/// Per-call flags (`RWF_*`) for `preadv2(2)` and `pwritev2(2)`.
#[derive(Clone, Copy)]
pub struct RwFlags(c_int);

impl RwFlags {
    const SUPPORTED: c_int =
        RWF_HIPRI | RWF_DSYNC | RWF_SYNC | RWF_NOWAIT | RWF_APPEND | RWF_NOAPPEND;

    pub const fn empty() -> Self {
        Self(0)
    }

    pub fn from_raw(raw: c_int) -> Result<Self, Errno> {
        if raw & !Self::SUPPORTED != 0 {
            return Err(Errno::ENOTSUP);
        }

        let flags = Self(raw);
        if flags.append() && flags.noappend() {
            return Err(Errno::EINVAL);
        }

        Ok(flags)
    }

    pub const fn sync(self) -> bool {
        self.0 & (RWF_DSYNC | RWF_SYNC) != 0
    }

    const fn nowait(self) -> bool {
        self.0 & RWF_NOWAIT != 0
    }

    const fn append(self) -> bool {
        self.0 & RWF_APPEND != 0
    }

    const fn noappend(self) -> bool {
        self.0 & RWF_NOAPPEND != 0
    }
}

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

#[derive(Clone, Copy)]
pub enum DirentFormat {
    /// `struct linux_dirent` in `getdents(2)`.
    Dirent,
    /// `struct linux_dirent64` in `getdents64(2)`.
    Dirent64,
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

    pub fn set_status_flags(&self, flags: c_int) {
        let mut mutable = self.mutable.lock();
        mutable.flags &= !STATUS_FLAGS;
        mutable.flags |= flags & STATUS_FLAGS;
    }

    pub fn set_nonblocking(&self, nonblocking: bool) {
        let mut mutable = self.mutable.lock();
        if nonblocking {
            mutable.flags |= O_NONBLOCK;
        } else {
            mutable.flags &= !O_NONBLOCK;
        }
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

    fn check_readable(&self) -> Result<(), Errno> {
        match self.flags() & O_ACCMODE {
            O_RDONLY | O_RDWR => Ok(()),
            _ => Err(Errno::EBADF),
        }
    }

    fn check_writable(&self) -> Result<(), Errno> {
        match self.flags() & O_ACCMODE {
            O_WRONLY | O_RDWR => Ok(()),
            _ => Err(Errno::EBADF),
        }
    }

    pub fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RwFlags,
    ) -> Result<usize, Errno> {
        self.check_readable()?;
        let nonblocking = self.nonblocking() || flags.nowait();
        let mut pos = self.lock_pos();
        self.file.read(ctx, buf, &mut pos, nonblocking)
    }

    pub fn pread(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        offset: usize,
        flags: RwFlags,
    ) -> Result<usize, Errno> {
        if !self.file.is_seekable() {
            return Err(Errno::ESPIPE);
        }

        self.check_readable()?;
        let nonblocking = self.nonblocking() || flags.nowait();
        let mut pos = offset;
        self.file.read(ctx, buf, &mut pos, nonblocking)
    }

    pub fn pwrite(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        offset: usize,
        flags: RwFlags,
    ) -> Result<usize, Errno> {
        if !self.file.is_seekable() {
            return Err(Errno::ESPIPE);
        }

        self.check_writable()?;
        let nonblocking = self.nonblocking() || flags.nowait();
        let append = (self.append() || flags.append()) && !flags.noappend();
        let mut pos = offset;
        self.file.write(ctx, buf, &mut pos, append, nonblocking)
    }

    fn do_write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        flags: RwFlags,
    ) -> Result<usize, Errno> {
        self.check_writable()?;
        let nonblocking = self.nonblocking() || flags.nowait();
        let append = (self.append() || flags.append()) && !flags.noappend();
        let mut pos = self.lock_pos();
        self.file.write(ctx, buf, &mut pos, append, nonblocking)
    }

    pub fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        flags: RwFlags,
    ) -> Result<usize, Errno> {
        match self.do_write(ctx, buf, flags) {
            Ok(n) => Ok(n),
            Err(Errno::EPIPE) => {
                // On EPIPE, trigger PIPE signal before returning the error.
                if let Some(thread) = ctx.thread() {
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

    /// Writes directory entries to `buf`.
    pub fn getdents(&self, buf: &mut UserBufMut<'_>, format: DirentFormat) -> Result<usize, Errno> {
        let mut pos = self.pos.lock();
        let mut written = 0;
        loop {
            let offset = DirOffset::new(*pos);
            let Some((entry, next_offset)) = self.file.readdir(offset)? else {
                break;
            };

            // Calculate the length of this entry.
            let name_len = entry.name.len() + 1;
            let unpadded_len = size_of::<DirentHeader>() + size_of::<u8>() /* d_type */ + name_len;
            let reclen = align_up(unpadded_len, DIRENT_ALIGN);
            if reclen > buf.remaining() {
                if written == 0 {
                    // The buffer is too small for even one entry.
                    return Err(Errno::EINVAL);
                }

                break;
            }

            let d_type = match entry.inode {
                INode::Dir(_) => DT_DIR,
                INode::File(_) => DT_REG,
                INode::Symlink(_) => DT_LNK,
            };

            buf.write_pod(&DirentHeader {
                d_ino: *pos as u64 + 1,
                d_off: next_offset.as_usize() as i64,
                d_reclen: reclen as u16,
            })?;

            // The formats differ only in the position of `d_type`.
            let padding_len = reclen - unpadded_len;
            match format {
                DirentFormat::Dirent => {
                    buf.write(&entry.name)?;
                    buf.write(&[0])?;
                    buf.advance(padding_len)?;
                    buf.write(&[d_type])?;
                }
                DirentFormat::Dirent64 => {
                    buf.write(&[d_type])?;
                    buf.write(&entry.name)?;
                    buf.write(&[0])?;
                    buf.advance(padding_len)?;
                }
            }

            written += reclen;
            *pos = next_offset.as_usize();
        }

        Ok(written)
    }

    pub fn recvmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
    ) -> Result<(RecvLen, SockAddr), Errno> {
        let nonblocking = self.nonblocking() || flags.dontwait();
        self.file.recvmsg(ctx, buf, flags, nonblocking)
    }

    pub fn sendmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        dest: Option<SockAddr>,
        flags: c_int,
    ) -> Result<usize, Errno> {
        let nonblocking = self.nonblocking() || flags & MSG_DONTWAIT != 0;
        match self.file.sendmsg(ctx, buf, dest, flags, nonblocking) {
            Ok(n) => Ok(n),
            Err(Errno::EPIPE) => {
                if flags & MSG_NOSIGNAL == 0
                    && let Some(thread) = ctx.thread()
                {
                    let _ = thread.queue_signal(Signal::PIPE);
                }

                Err(Errno::EPIPE)
            }
            Err(error) => Err(error),
        }
    }

    pub fn connect(&self, ctx: Context<'_>, addr: SockAddr) -> Result<(), Errno> {
        self.file.connect(ctx, addr, self.nonblocking())
    }

    pub fn accept(&self, ctx: Context<'_>) -> Result<Arc<dyn FileLike>, Errno> {
        self.file.accept(ctx, self.nonblocking())
    }

    pub fn flock(
        &self,
        ctx: Context<'_>,
        mode: FileLockMode,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        self.file.flock(ctx, &self.flock_holder, mode, nonblocking)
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
