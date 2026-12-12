use alloc::sync::Arc;
use core::cmp::min;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::imagefs::ImageFs;
use crate::wait_queue::Sleep;

pub struct ImageFile {
    fs: Arc<ImageFs>,
    stat: Stat,
    data_off: usize,
}

impl ImageFile {
    pub fn new(fs: Arc<ImageFs>, stat: Stat, data_off: usize) -> Self {
        Self { fs, stat, data_off }
    }
}

impl FileLike for ImageFile {
    fn fs(&self) -> &dyn FileSystem {
        &*self.fs
    }

    fn read(
        &self,
        buf: &mut [u8],
        pos: &mut usize,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let size = self.stat.st_size as usize;
        if offset >= size {
            return Ok(0);
        }

        let len = min(buf.len(), size - offset);
        self.fs
            .disk()
            .read(self.data_off + offset, &mut buf[..len])?;
        *pos += len;
        Ok(len)
    }

    fn write(
        &self,
        _buf: &[u8],
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        Err(Errno::EROFS)
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        Err(Errno::EROFS)
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        Ok(self.stat.st_size as usize)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(self.stat)
    }
}
