use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::blk::Blk;

use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::stat::S_IFBLK;
use crate::types::sys::stat::S_IFCHR;
use crate::types::sys::stat::Stat;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DirEntry;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;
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

/// `/dev/urandom`.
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

pub struct BlkDevice {
    blk: Blk,
}

impl FileLike for BlkDevice {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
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

impl FileSystem for DevFs {}

pub static DEV_FS: DevFs = DevFs { _private: () };

impl DevFs {
    pub fn new(vda: Option<Blk>) -> MemDir {
        let null = Null::new();
        let mut entries = Vec::from([
            DirEntry::new(b"null", INode::File(Arc::new(null))),
            DirEntry::new(b"zero", INode::File(Arc::new(Zero))),
            DirEntry::new(b"urandom", INode::File(Arc::new(URandom))),
        ]);

        if let Some(blk) = vda {
            let device = BlkDevice { blk };
            entries.push(DirEntry::new(b"vda", INode::File(Arc::new(device))));
        }

        MemDir::with_entries(&DEV_FS, entries)
    }
}
