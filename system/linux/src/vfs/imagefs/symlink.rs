use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::FileSystem;
use crate::vfs::Symlink;
use crate::vfs::imagefs::ImageFs;

pub struct ImageSymlink {
    fs: Arc<ImageFs>,
    stat: Stat,
    data_off: usize,
}

impl ImageSymlink {
    pub fn new(fs: Arc<ImageFs>, stat: Stat, data_off: usize) -> Self {
        Self { fs, stat, data_off }
    }
}

impl Symlink for ImageSymlink {
    fn fs(&self) -> &dyn FileSystem {
        &*self.fs
    }

    fn readlink(&self, _ctx: Context<'_>) -> Result<Arc<[u8]>, Errno> {
        let mut target: Vec<u8> = vec![0; self.stat.st_size as usize];
        let mut buf = UserBufMut::from_slice(&mut target);
        self.fs
            .disk()
            .read(self.data_off, buf.remaining(), &mut buf)?;
        Ok(target.into())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(self.stat)
    }
}
