use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::OnceCell;
use core::cmp::min;
use core::ptr;
use core::slice;

use ftl::blk::Blk;
use ftl::time::WallTime;

use crate::process::Process;
use crate::thread::Thread;
use crate::types;
use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_short;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::stat::Stat;
use crate::user::UserSlice;
use crate::wait_queue::SleepGuard;
use crate::wait_queue::WaitQueue;

mod console;
mod devfs;
mod directory;
mod embedded_file;
mod epoll;
mod eventfd;
mod filesystem;
mod flock;
mod ftlfs;
mod imagefs;
mod inode;
mod path;
mod pipe;
mod procfs;
mod rename;
mod root_dir;
mod symlink;
mod tmpfs;
mod tty;

pub use console::Console;
pub use devfs::DEV_FS;
pub use devfs::DevFs;
pub use devfs::Null;
pub use directory::DirEntry;
pub use directory::DirOffset;
pub use directory::Directory;
pub use directory::MemDir;
pub use directory::OpenedDir;
pub use directory::RenameMode;
pub use embedded_file::EmbeddedFile;
pub use epoll::Epoll;
pub use eventfd::EventFd;
pub use filesystem::ANON_FS;
pub use filesystem::FileSystem;
pub use filesystem::is_same_fs;
pub use flock::FileLock;
pub use flock::FileLockHolder;
pub use flock::FileLockMode;
pub use ftlfs::FTL_FS;
pub use ftlfs::FtlFs;
pub use imagefs::ImageFs;
pub use inode::INode;
pub use path::MAX_FOLLOWS;
pub use path::PathNode;
pub use pipe::Pipe;
pub use procfs::ProcFs;
pub use root_dir::build_root_dir;
pub use symlink::Symlink;
pub use tmpfs::TmpDir;
pub use tty::Tty;

pub fn addr_as_ino<T: ?Sized>(obj: &T) -> u64 {
    ptr::from_ref(obj).addr() as u64
}

pub struct IoVecSlice<'a> {
    iovecs: &'a [types::sys::uio::IoVec],
}

impl<'a> IoVecSlice<'a> {
    pub fn new(iov: *const types::sys::uio::IoVec, count: usize) -> Self {
        let iovecs = unsafe { slice::from_raw_parts(iov, count) };
        Self { iovecs }
    }

    pub fn total_len(&self) -> usize {
        let mut total = 0;
        for iovec in self.iovecs {
            total += iovec.iov_len;
        }
        total
    }

    pub fn buffers(&self) -> impl Iterator<Item = &[u8]> {
        self.iovecs
            .iter()
            .filter(|iovec| {
                // Buffer pointer may be null if iov_len is 0, but it is invalid
                // for Rust slices. Skip such iovecs.
                iovec.iov_len != 0
            })
            .map(|iovec| unsafe {
                slice::from_raw_parts(iovec.iov_base as *const u8, iovec.iov_len)
            })
    }

    pub fn buffers_mut(&self) -> impl Iterator<Item = &mut [u8]> {
        self.iovecs
            .iter()
            .filter(|iovec| iovec.iov_len != 0)
            .map(|iovec| unsafe {
                slice::from_raw_parts_mut(iovec.iov_base as *mut u8, iovec.iov_len)
            })
    }

    pub fn scatter(&self, src: &[u8]) -> usize {
        let mut copied = 0;
        for dst in self.buffers_mut() {
            let len = min(dst.len(), src.len() - copied);
            dst[..len].copy_from_slice(&src[copied..copied + len]);
            copied += len;
        }
        copied
    }

    pub fn gather(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.total_len());
        for src in self.buffers() {
            bytes.extend_from_slice(src);
        }
        bytes
    }
}

/// The context of VFS operations.
///
/// This object is used to get the current thread/process, or doing a blocking
/// operation, like waiting on a wait queue.
///
/// # Blocking the current thread
///
/// Here's a typical implementation of a blocking read:
///
/// ```no_run
/// impl FileLike for MyFile {
///     fn read(&self, ctx: Context<'_>, buf: &mut [u8]) -> Result<usize, Errno> {
///         let guard = ctx.guard(&self.wait_queue);
///         loop {
///              // Read the data if available.
///             let mut data = self.data.lock();
///             if !data.is_empty() {
///                 let n = data.read(buf)?;
///                 return Ok(n);
///             }
///
///             // No data to read. Before waiting, check if the thread was
///             // interrupted.
///             if guard.is_interrupted() {
///                 return Err(Errno::EINTR);
///             }
///
///             // Need to sleep. Subscribe to the wait queue.
///             if !guard.is_subscribed() {
///                 guard.subscribe()?;
///
///                 // Check the data again in case it became available while
///                 // we were subscribing to the queue.
///                 continue;
///             }
///
///             // Wait for self.wait_queue, or a signal.
///             guard.wait()?;
///         }
///     }
/// }
/// ```
#[derive(Clone, Copy)]
pub enum Context<'a> {
    System,
    Thread {
        thread: &'a Thread,
        process: &'a Process,
    },
}

impl<'a> Context<'a> {
    pub fn from_thread(thread: &'a Thread, process: &'a Process) -> Self {
        Context::Thread { thread, process }
    }

    /// Returns the current thread.
    ///
    /// `None` if the operation is not performed by a thread.
    pub fn thread(self) -> Option<&'a Thread> {
        match self {
            Context::System => None,
            Context::Thread { thread, .. } => Some(thread),
        }
    }

    /// Creates a guard for a blocking operation. See the example above.
    pub fn guard<'b>(self, wq: &'b WaitQueue) -> SleepGuard<'b>
    where
        'a: 'b,
    {
        match self {
            Context::System => {
                SleepGuard::Uninterruptible {
                    wq,
                    guard: OnceCell::new(),
                }
            }
            Context::Thread { thread, process } => {
                SleepGuard::Interruptible {
                    wq,
                    thread,
                    process,
                    set: OnceCell::new(),
                }
            }
        }
    }
}

pub trait FileLike: Send + Sync {
    fn fs(&self) -> &dyn FileSystem;

    /// `Some(file)` for a new file object for each open. `None` if all opens
    /// share `self`.
    fn open(&self, ctx: Context<'_>) -> Result<Option<Arc<dyn FileLike>>, Errno> {
        let _ = ctx;
        Ok(None)
    }

    fn bind(&self, addr: SockAddr) -> Result<(), Errno> {
        let _ = addr;
        Err(Errno::ENOTSUP)
    }

    fn listen(&self, backlog: c_int) -> Result<(), Errno> {
        let _ = backlog;
        Err(Errno::ENOTSUP)
    }

    fn accept(&self, ctx: Context<'_>, nonblocking: bool) -> Result<Arc<dyn FileLike>, Errno> {
        let _ = nonblocking;
        let _ = ctx;
        Err(Errno::ENOTSUP)
    }

    fn connect(&self, ctx: Context<'_>, addr: SockAddr, nonblocking: bool) -> Result<(), Errno> {
        let _ = (ctx, addr, nonblocking);
        Err(Errno::ENOTSOCK)
    }

    fn peer_addr(&self) -> Result<SockAddr, Errno> {
        Err(Errno::ENOTSUP)
    }

    fn local_addr(&self) -> Result<SockAddr, Errno> {
        Err(Errno::ENOTSOCK)
    }

    fn recvmsg(
        &self,
        ctx: Context<'_>,
        iovecs: &IoVecSlice,
        flags: c_int,
        nonblocking: bool,
    ) -> Result<(usize, SockAddr), Errno> {
        let _ = (ctx, iovecs, flags, nonblocking);
        Err(Errno::ENOTSOCK)
    }

    fn sendmsg(
        &self,
        ctx: Context<'_>,
        iovecs: &IoVecSlice,
        dest: Option<SockAddr>,
        flags: c_int,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let _ = (ctx, iovecs, dest, flags, nonblocking);
        Err(Errno::ENOTSOCK)
    }

    fn setsockopt(&self, level: c_int, optname: c_int, optval: UserSlice<u8>) -> Result<(), Errno> {
        let _ = (level, optname, optval);
        Err(Errno::ENOTSUP)
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        let _ = (level, optname);
        Err(Errno::ENOTSOCK)
    }

    fn linger(&self, _ctx: Context<'_>) -> Result<(), Errno> {
        Ok(())
    }

    fn close(&self) {}

    fn shutdown(&self, _how: c_int) -> Result<(), Errno> {
        Err(Errno::ENOTSOCK)
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut [u8],
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let _ = buf;
        let _ = pos;
        let _ = nonblocking;
        let _ = ctx;
        Err(Errno::ENOTSUP)
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &[u8],
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let _ = buf;
        let _ = pos;
        let _ = append;
        let _ = nonblocking;
        let _ = ctx;
        Err(Errno::ENOTSUP)
    }

    fn readv(
        &self,
        ctx: Context<'_>,
        iovecs: &IoVecSlice,
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let mut total = 0;
        for buf in iovecs.buffers_mut() {
            match self.read(ctx, buf, pos, nonblocking || total > 0) {
                Ok(n) if n < buf.len() => {
                    // Partial write.
                    total += n;
                    break;
                }
                Ok(n) => {
                    total += n;
                }
                Err(_) if total > 0 => {
                    // Read failed this time, but some data were successfully
                    // read.
                    break;
                }
                Err(error) => return Err(error),
            }
        }

        Ok(total)
    }

    fn writev(
        &self,
        ctx: Context<'_>,
        iovecs: &IoVecSlice,
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let mut total = 0;
        for buf in iovecs.buffers() {
            match self.write(ctx, buf, pos, append, nonblocking) {
                Ok(n) if n < buf.len() => {
                    // Partial write.
                    total += n;
                    break;
                }
                Ok(n) => {
                    total += n;
                }
                Err(_) if total > 0 => {
                    // Write failed this time, but some data were successfully
                    // written.
                    break;
                }
                Err(error) => return Err(error),
            }
        }

        Ok(total)
    }

    fn readdir(&self, offset: DirOffset) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        let _ = offset;
        Err(Errno::ENOTDIR)
    }

    fn truncate(&self, len: usize) -> Result<(), Errno> {
        let _ = len;
        Err(Errno::EINVAL)
    }

    fn pnode(&self) -> Option<Arc<PathNode>> {
        None
    }

    fn is_seekable(&self) -> bool {
        false
    }

    fn size(&self) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Err(Errno::ENOTSUP)
    }

    fn chmod(&self, mode: u32) -> Result<(), Errno> {
        let _ = mode;
        Err(Errno::EPERM)
    }

    fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        let _ = (atime, mtime);
        Err(Errno::EPERM)
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let _ = (uid, gid);
        Err(Errno::EPERM)
    }

    fn fsync(&self) -> Result<(), Errno> {
        Err(Errno::EINVAL)
    }

    fn ioctl(&self, _cmd: c_ulong, _arg: usize) -> Result<c_long, Errno> {
        Err(Errno::ENOTTY)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        // Already ready by default (regular files and directories).
        Ok(POLLIN | POLLOUT)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        None
    }

    fn flock(
        &self,
        ctx: Context<'_>,
        holder: &FileLockHolder,
        mode: FileLockMode,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        let _ = (ctx, holder, mode, nonblocking);
        Err(Errno::ENOLCK)
    }

    fn funlock(&self, holder: &FileLockHolder) {
        let _ = holder;
    }

    fn as_epoll(&self) -> Option<&Epoll> {
        None
    }

    fn as_blk(&self) -> Option<&Blk> {
        None
    }
}
