use alloc::sync::Arc;

use ftl::quota::Quota;
use ftl::vmo::Vmo;

use crate::container::Fork;
use crate::net::TcpIp;
use crate::types::sys::statfs::Statfs;
use crate::vfs::DirEntry;
use crate::vfs::Directory;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;

const FS_TYPE: i64 = 0x46544c46; // "FTLF"

pub struct FtlFs {
    _private: (),
}

impl FileSystem for FtlFs {
    fn statfs(&self) -> Statfs {
        Statfs::new(FS_TYPE)
    }
}

pub static FTL_FS: FtlFs = FtlFs { _private: () };

impl FtlFs {
    pub fn new(
        quota: Arc<Quota>,
        image: Vmo,
        network: Arc<TcpIp>,
        devfs: Arc<dyn Directory>,
    ) -> MemDir {
        let fork = Fork::new(quota, image, network, devfs);
        let fork_dir = MemDir::with_entries(
            &FTL_FS,
            [DirEntry::new(b"fork", INode::File(Arc::new(fork)))],
        );

        MemDir::with_entries(
            &FTL_FS,
            [DirEntry::new(b"container", INode::Dir(Arc::new(fork_dir)))],
        )
    }
}
