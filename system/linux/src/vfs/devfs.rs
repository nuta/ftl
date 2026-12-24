use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::blk::Blk;

use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::stat::S_IFBLK;
use crate::types::sys::stat::S_IFCHR;
use crate::types::sys::stat::Stat;
use crate::types::sys::statfs::Statfs;
use crate::types::sys::statfs::TMPFS_TYPE;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DirEntry;
use crate::vfs::DirOffset;
use crate::vfs::Directory;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;
use crate::vfs::TmpDir;
use crate::vfs::addr_as_ino;

const DEV_CHUNK_SIZE: usize = 256;

/// `/dev/null`.
pub struct Null {
    _private: (),
}

impl Null {
    pub const fn new() -> Self {
        Self { _private: () }
    }
}

impl FileLike for Null {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn read(
        &self,
        _ctx: Context<'_>,
        _buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        // Always EOF.
        Ok(0)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.remaining())
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        // Ignore `O_TRUNC`.
        Ok(())
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        Ok(0)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        Ok(POLLIN | POLLOUT)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFCHR | 0o666, 0))
    }
}

/// `/dev/zero`.
struct Zero;

impl FileLike for Zero {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn read(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let zeroes = [0u8; DEV_CHUNK_SIZE];
        let mut total = 0;
        while !buf.is_empty() {
            total += buf.write(&zeroes)?;
        }

        Ok(total)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.remaining())
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        // Ignore `O_TRUNC`.
        Ok(())
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        Ok(0)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        Ok(POLLIN | POLLOUT)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFCHR | 0o666, 0))
    }
}

/// `/dev/random` and `/dev/urandom`.
struct URandom;

impl FileLike for URandom {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn read(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        crate::random::read_into(buf)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.remaining())
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        // Ignore `O_TRUNC`.
        Ok(())
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        Ok(0)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        Ok(POLLIN | POLLOUT)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFCHR | 0o666, 0))
    }
}

/// `/dev/fd/N`, `/dev/stdin`, `/dev/stdout` and `/dev/stderr`.
struct FdFile {
    fd: c_int,
}

impl FdFile {
    pub const fn new(fd: c_int) -> Self {
        Self { fd }
    }
}

impl FileLike for FdFile {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn open(&self, ctx: Context<'_>) -> Result<Option<Arc<dyn FileLike>>, Errno> {
        let Some(thread) = ctx.thread() else {
            return Err(Errno::ENOENT);
        };

        let process = thread.process();
        let fd_table = process.fd_table().lock();
        let open_file = fd_table.get(self.fd)?;
        Ok(Some(open_file.file().clone()))
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        // Ignore `O_TRUNC`.
        Ok(())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFCHR | 0o620, 0))
    }
}

fn str_to_int(text: &[u8]) -> Result<c_int, Errno> {
    if text.is_empty() {
        return Err(Errno::ENOENT);
    }

    let mut fd: c_int = 0;
    for byte in text {
        if !byte.is_ascii_digit() {
            return Err(Errno::ENOENT);
        }

        let digit = c_int::from(byte - b'0');
        let Some(shifted) = fd.checked_mul(10) else {
            return Err(Errno::ENOENT);
        };

        let Some(next) = shifted.checked_add(digit) else {
            return Err(Errno::ENOENT);
        };

        fd = next;
    }

    Ok(fd)
}

/// `/dev/fd`.
pub struct FdDir;

impl Directory for FdDir {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn lookup(&self, name: &[u8]) -> Result<INode, Errno> {
        let fd = str_to_int(name)?;
        Ok(INode::File(Arc::new(FdFile::new(fd))))
    }

    fn readdir(&self, _offset: DirOffset) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        Ok(None)
    }
}

pub struct BlkDevice {
    blk: Blk,
}

impl FileLike for BlkDevice {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        // Ignore `O_TRUNC`.
        Ok(())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFBLK | 0o600, 0))
    }

    fn as_blk(&self) -> Option<&Blk> {
        Some(&self.blk)
    }
}

/// The device file system (`/dev`).
pub struct DevFs {
    _private: (),
}

impl FileSystem for DevFs {
    fn statfs(&self) -> Statfs {
        Statfs::new(TMPFS_TYPE)
    }
}

pub static DEV_FS: DevFs = DevFs { _private: () };

impl DevFs {
    pub fn new(vda: Option<Blk>) -> MemDir {
        let null = Null::new();
        let mut entries = Vec::from([
            DirEntry::new(b"null", INode::File(Arc::new(null))),
            DirEntry::new(b"zero", INode::File(Arc::new(Zero))),
            DirEntry::new(b"random", INode::File(Arc::new(URandom))),
            DirEntry::new(b"urandom", INode::File(Arc::new(URandom))),
            DirEntry::new(b"shm", INode::Dir(Arc::new(TmpDir::new_root(0o1777)))),
            DirEntry::new(b"fd", INode::Dir(Arc::new(FdDir))),
            DirEntry::new(b"stdin", INode::File(Arc::new(FdFile::new(0)))),
            DirEntry::new(b"stdout", INode::File(Arc::new(FdFile::new(1)))),
            DirEntry::new(b"stderr", INode::File(Arc::new(FdFile::new(2)))),
        ]);

        if let Some(blk) = vda {
            let device = BlkDevice { blk };
            entries.push(DirEntry::new(b"vda", INode::File(Arc::new(device))));
        }

        MemDir::with_entries(&DEV_FS, entries)
    }
}
