use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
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

    fn readlink(&self) -> Result<Arc<[u8]>, Errno> {
        let mut target: Vec<u8> = vec![0; self.stat.st_size as usize];
        self.fs.disk().read(self.data_off, &mut target)?;
        Ok(target.into())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(self.stat)
    }
}
