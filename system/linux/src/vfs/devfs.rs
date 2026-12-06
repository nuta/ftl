use alloc::sync::Arc;

use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::stat::S_IFCHR;
use crate::types::sys::stat::Stat;
use crate::vfs::DirEntry;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;
use crate::vfs::addr_as_ino;
use crate::wait_queue::Sleep;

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
        _buf: &mut [u8],
        _pos: &mut usize,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        // Always EOF.
        Ok(0)
    }

    fn write(
        &self,
        buf: &[u8],
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.len())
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
        buf: &mut [u8],
        _pos: &mut usize,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        buf.fill(0);
        Ok(buf.len())
    }

    fn write(
        &self,
        buf: &[u8],
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.len())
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
        buf: &mut [u8],
        _pos: &mut usize,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        crate::random::read(buf)?;
        Ok(buf.len())
    }

    fn write(
        &self,
        buf: &[u8],
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        // Discard the data.
        Ok(buf.len())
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

/// The device file system (`/dev`).
pub struct DevFs {
    _private: (),
}

impl FileSystem for DevFs {}

pub static DEV_FS: DevFs = DevFs { _private: () };

impl DevFs {
    pub fn new() -> MemDir {
        let null = Null::new();
        MemDir::with_entries(
            &DEV_FS,
            [
                DirEntry::new(b"null", INode::File(Arc::new(null))),
                DirEntry::new(b"zero", INode::File(Arc::new(Zero))),
                DirEntry::new(b"urandom", INode::File(Arc::new(URandom))),
            ],
        )
    }
}
