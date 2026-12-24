use alloc::boxed::Box;
use alloc::sync::Arc;

use ftl::blk::Blk;
use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;
use ftl::quota::Quota;

use crate::types::errno::Errno;
use crate::types::sys::stat::S_IFDIR;
use crate::types::sys::stat::S_IFLNK;
use crate::types::sys::stat::S_IFMT;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::types::sys::statfs::ST_RDONLY;
use crate::types::sys::statfs::Statfs;
use crate::user::UserBufMut;
use crate::vfs::Directory;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::imagefs::disk::EmbeddedDisk;
use crate::vfs::imagefs::format::FsHeader;
use crate::vfs::imagefs::format::Inode;
use crate::vfs::imagefs::format::MAGIC;
use crate::vfs::imagefs::format::VERSION;
use crate::vfs::imagefs::format::from_bytes;
use crate::vm::PAGE_SIZE;

mod dir;
mod disk;
mod file;
mod format;
mod symlink;

use dir::ImageDir;
use disk::BlkDisk;
use disk::Disk;
use file::ImageFile;
use symlink::ImageSymlink;

const FS_TYPE: i64 = 0x494d4746; // "IMGF"

pub struct ImageFs {
    disk: Mutex<Box<dyn Disk>>,
    num_inodes: u32,
    inode_table_off: usize,
}

impl FileSystem for ImageFs {
    fn statfs(&self) -> Statfs {
        let capacity = self.disk().capacity();
        let mut statfs = Statfs::new(FS_TYPE);
        statfs.f_blocks = capacity.div_ceil(PAGE_SIZE as u64);
        statfs.f_files = self.num_inodes as u64;
        statfs.f_flags |= ST_RDONLY;
        statfs
    }
}

impl ImageFs {
    pub fn mount(quota: &Quota, blk: Blk) -> Result<Arc<dyn Directory>, Errno> {
        let disk = BlkDisk::new(quota, blk)?;
        Self::mount_disk(Box::new(disk))
    }

    pub fn mount_embedded(data: &'static [u8]) -> Result<Arc<dyn Directory>, Errno> {
        Self::mount_disk(Box::new(EmbeddedDisk::new(data)))
    }

    fn mount_disk(disk: Box<dyn Disk>) -> Result<Arc<dyn Directory>, Errno> {
        let mut raw = [0u8; size_of::<FsHeader>()];
        let mut buf = UserBufMut::from_slice(&mut raw);
        disk.read(0, buf.remaining(), &mut buf)?;
        let Some(header) = from_bytes::<FsHeader>(&raw) else {
            return Err(Errno::EIO);
        };

        if &header.magic != MAGIC {
            return Err(Errno::EINVAL);
        }

        if header.version != VERSION {
            return Err(Errno::EINVAL);
        }

        let capacity = disk.capacity();
        if header.image_size > capacity {
            return Err(Errno::EIO);
        }

        let fs = Arc::new(Self {
            disk: Mutex::new(disk),
            num_inodes: header.num_inodes,
            inode_table_off: header.inode_table_off as usize,
        });

        let INode::Dir(root) = fs.open_inode(header.root_ino)? else {
            return Err(Errno::ENOTDIR);
        };

        Ok(root)
    }

    fn disk(&self) -> MutexGuard<'_, Box<dyn Disk>> {
        self.disk.lock()
    }

    fn open_inode(self: &Arc<Self>, ino: u32) -> Result<INode, Errno> {
        if ino >= self.num_inodes {
            return Err(Errno::EIO);
        }

        let mut raw = [0u8; size_of::<Inode>()];
        let offset = self.inode_table_off + (ino as usize) * size_of::<Inode>();
        let mut buf = UserBufMut::from_slice(&mut raw);
        self.disk().read(offset, buf.remaining(), &mut buf)?;
        let Some(inode) = from_bytes::<Inode>(&raw) else {
            return Err(Errno::EIO);
        };

        let data_off = inode.data_off as usize;

        let mut stat = Stat::new(ino as u64, inode.mode, inode.size as usize);
        stat.set_nlink(inode.nlink);
        stat.st_atime = inode.mtime;
        stat.st_mtime = inode.mtime;
        stat.st_ctime = inode.mtime;

        let fs = self.clone();
        match inode.mode & S_IFMT {
            S_IFDIR => {
                let dir = ImageDir::new(fs, stat, data_off);
                Ok(INode::Dir(Arc::new(dir)))
            }
            S_IFREG => {
                let file = ImageFile::new(fs, stat, data_off);
                Ok(INode::File(Arc::new(file)))
            }
            S_IFLNK => {
                let symlink = ImageSymlink::new(fs, stat, data_off);
                Ok(INode::Symlink(Arc::new(symlink)))
            }
            _ => Err(Errno::EIO),
        }
    }
}
