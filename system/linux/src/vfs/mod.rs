use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::min;
use core::ptr;
use core::slice;

use ftl::blk::Blk;
use ftl::time::WallTime;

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
use crate::wait_queue::Sleep;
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

pub trait FileLike: Send + Sync {
    fn fs(&self) -> &dyn FileSystem;

    /// Returns `Some(file)` for files that have per-open-file states.
    fn open(&self) -> Result<Option<Arc<dyn FileLike>>, Errno> {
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

    fn accept(&self, nonblocking: bool, sleep: Sleep<'_>) -> Result<Arc<dyn FileLike>, Errno> {
        let _ = nonblocking;
        let _ = sleep;
        Err(Errno::ENOTSUP)
    }

    fn connect(&self, addr: SockAddr, nonblocking: bool, sleep: Sleep<'_>) -> Result<(), Errno> {
        let _ = (addr, nonblocking, sleep);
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
        iovecs: &IoVecSlice,
        flags: c_int,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<(usize, SockAddr), Errno> {
        let _ = (iovecs, flags, nonblocking, sleep);
        Err(Errno::ENOTSOCK)
    }

    fn sendmsg(
        &self,
        iovecs: &IoVecSlice,
        dest: Option<SockAddr>,
        flags: c_int,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let _ = (iovecs, dest, flags, nonblocking, sleep);
        Err(Errno::ENOTSOCK)
    }

    fn setsockopt(
        &self,
        level: c_int,
        optname: c_int,
        optval: *const u8,
        optlen: usize,
    ) -> Result<(), Errno> {
        let _ = (level, optname, optval, optlen);
        Err(Errno::ENOTSUP)
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        let _ = (level, optname);
        Err(Errno::ENOTSOCK)
    }

    fn linger(&self, _sleep: Sleep<'_>) -> Result<(), Errno> {
        Ok(())
    }

    fn close(&self) {}

    fn shutdown(&self, _how: c_int) -> Result<(), Errno> {
        Err(Errno::ENOTSOCK)
    }

    fn read(
        &self,
        buf: &mut [u8],
        pos: &mut usize,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let _ = buf;
        let _ = pos;
        let _ = nonblocking;
        let _ = sleep;
        Err(Errno::ENOTSUP)
    }

    fn write(
        &self,
        buf: &[u8],
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let _ = buf;
        let _ = pos;
        let _ = append;
        let _ = nonblocking;
        let _ = sleep;
        Err(Errno::ENOTSUP)
    }

    fn readv(
        &self,
        iovecs: &IoVecSlice,
        pos: &mut usize,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let mut total = 0;
        for buf in iovecs.buffers_mut() {
            match self.read(buf, pos, nonblocking || total > 0, sleep) {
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
        iovecs: &IoVecSlice,
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let mut total = 0;
        for buf in iovecs.buffers() {
            match self.write(buf, pos, append, nonblocking, sleep) {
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
        holder: &FileLockHolder,
        mode: FileLockMode,
        nonblocking: bool,
        sleep: Sleep<'_>,
    ) -> Result<(), Errno> {
        let _ = (holder, mode, nonblocking, sleep);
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
