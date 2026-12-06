use core::cmp::min;

use crate::types::errno::Errno;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::vfs::ANON_FS;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::addr_as_ino;
use crate::wait_queue::Sleep;

/// A file that is embedded into the system's binary.
pub struct EmbeddedFile {
    data: &'static [u8],
}

impl EmbeddedFile {
    pub const fn new(data: &'static [u8]) -> Self {
        Self { data }
    }
}

impl FileLike for EmbeddedFile {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn read(
        &self,
        buf: &mut [u8],
        pos: &mut usize,
        _nonblocking: bool,
        _sleep: Sleep<'_>,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let len = self.data.len();
        if offset >= len {
            return Ok(0);
        }

        let copy_len = min(buf.len(), len - offset);
        buf[..copy_len].copy_from_slice(&self.data[offset..offset + copy_len]);
        *pos += copy_len;
        Ok(copy_len)
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        Ok(self.data.len())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        let ino = addr_as_ino(self.data);
        Ok(Stat::new(ino, S_IFREG | 0o755, self.data.len()))
    }
}
