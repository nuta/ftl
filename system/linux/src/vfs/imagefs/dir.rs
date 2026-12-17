use alloc::sync::Arc;
use core::cmp::Ordering;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::user::UserBufMut;
use crate::vfs::DirEntry;
use crate::vfs::DirOffset;
use crate::vfs::Directory;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::imagefs::ImageFs;
use crate::vfs::imagefs::format::Dirent;
use crate::vfs::imagefs::format::from_bytes;

pub struct ImageDir {
    fs: Arc<ImageFs>,
    stat: Stat,
    data_off: usize,
}

impl ImageDir {
    pub fn new(fs: Arc<ImageFs>, stat: Stat, data_off: usize) -> Self {
        Self { fs, stat, data_off }
    }

    fn num_entries(&self) -> usize {
        self.stat.st_size as usize
    }

    fn read_entry(&self, index: usize) -> Result<Dirent, Errno> {
        let mut raw = [0u8; size_of::<Dirent>()];
        let offset = self.data_off + index * size_of::<Dirent>();
        let mut buf = UserBufMut::from_slice(&mut raw);
        self.fs.disk().read(offset, buf.remaining(), &mut buf)?;
        let Some(dirent) = from_bytes::<Dirent>(&raw) else {
            return Err(Errno::EIO);
        };

        Ok(dirent)
    }
}

impl Directory for ImageDir {
    fn fs(&self) -> &dyn FileSystem {
        &*self.fs
    }

    fn lookup(&self, name: &[u8]) -> Result<INode, Errno> {
        // Do a binary search for the entry.
        let mut lo = 0;
        let mut hi = self.num_entries();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let entry = self.read_entry(mid)?;
            match entry.name()?.cmp(name) {
                Ordering::Equal => return self.fs.open_inode(entry.ino),
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
            }
        }

        Err(Errno::ENOENT)
    }

    fn readdir(&self, offset: DirOffset) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        let index = offset.as_usize();
        if index >= self.num_entries() {
            return Ok(None);
        }

        let entry = self.read_entry(index)?;
        let name = entry.name()?;
        let inode = self.fs.open_inode(entry.ino)?;
        let next = DirOffset::new(index + 1);
        Ok(Some((DirEntry::new(name, inode), next)))
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(self.stat)
    }
}
