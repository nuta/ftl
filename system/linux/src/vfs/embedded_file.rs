use crate::types::errno::Errno;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::user::UserBufMut;
use crate::vfs::ANON_FS;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::addr_as_ino;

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
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let len = self.data.len();
        if offset >= len {
            return Ok(0);
        }

        let n = buf.write(&self.data[offset..])?;
        *pos += n;
        Ok(n)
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
