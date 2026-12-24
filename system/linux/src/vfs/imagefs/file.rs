use alloc::sync::Arc;
use core::cmp::min;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::user::Copied;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::FallocateMode;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::imagefs::ImageFs;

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
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let size = self.stat.st_size as usize;
        if offset >= size {
            return Ok(0);
        }

        let len = min(buf.remaining(), size - offset);
        let mut read_len = 0;
        loop {
            let disk_offset = self.data_off + offset + read_len;
            let copied = self.fs.disk().read(disk_offset, len - read_len, buf)?;
            match copied {
                Copied::All(_) => {
                    break;
                }
                Copied::UntilFault(n) => {
                    read_len += n;
                    buf.trigger_page_faults()?;
                }
            }
        }

        *pos += len;
        Ok(len)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        _buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        Err(Errno::EROFS)
    }

    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        Err(Errno::EROFS)
    }

    fn fallocate(&self, _end: usize, _mode: FallocateMode) -> Result<(), Errno> {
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
