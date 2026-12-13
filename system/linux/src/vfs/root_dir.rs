use alloc::sync::Arc;

use ftl::blk::Blk;
use ftl::quota::Quota;
use ftl::vmo::Vmo;
use ftl_types::handle::HandleRight;

use crate::net::TcpIp;
use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::vfs::DevFs;
use crate::vfs::DirEntry;
use crate::vfs::DirOffset;
use crate::vfs::Directory;
use crate::vfs::FileSystem;
use crate::vfs::FtlFs;
use crate::vfs::INode;
use crate::vfs::ImageFs;
use crate::vfs::ProcFs;
use crate::vfs::TmpDir;

#[cfg(feature = "embed_root_disk")]
static EMBEDDED_ROOT_DISK: Option<&[u8]> = Some(include_bytes!("../../../../disk.img"));

#[cfg(not(feature = "embed_root_disk"))]
static EMBEDDED_ROOT_DISK: Option<&[u8]> = None;

struct RootDir {
    disk: Arc<dyn Directory>,
    mounts: [DirEntry; 4],
}

impl RootDir {
    fn find_mount(&self, name: &[u8]) -> Option<&DirEntry> {
        for mount in &self.mounts {
            if *mount.name == *name {
                return Some(mount);
            }
        }

        None
    }

    fn is_mount_point(&self, name: &[u8]) -> bool {
        self.find_mount(name).is_some()
    }

    fn readdir_from_mounts(&self, index: usize) -> Option<(DirEntry, DirOffset)> {
        let mount = self.mounts.get(index)?;
        Some((mount.clone(), DirOffset::new(index + 1)))
    }

    fn readdir_from_disk(&self, index: usize) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        let num_mounts = self.mounts.len();
        let mut disk_offset = DirOffset::new(index - num_mounts);
        loop {
            match self.disk.readdir(disk_offset)? {
                None => return Ok(None),
                Some((entry, next)) if self.is_mount_point(&entry.name) => {
                    // We already visited the same entry in the mounts. Skip it.
                    disk_offset = next;
                }
                Some((entry, next)) => {
                    let next = DirOffset::new(num_mounts + next.as_usize());
                    return Ok(Some((entry, next)));
                }
            }
        }
    }
}

impl Directory for RootDir {
    fn fs(&self) -> &dyn FileSystem {
        self.disk.fs()
    }

    fn lookup(&self, name: &[u8]) -> Result<INode, Errno> {
        match self.find_mount(name) {
            Some(mount) => Ok(mount.inode.clone()),
            None => self.disk.lookup(name),
        }
    }

    fn readdir(&self, offset: DirOffset) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        let index = offset.as_usize();
        if let Some(entry) = self.readdir_from_mounts(index) {
            return Ok(Some(entry));
        }

        self.readdir_from_disk(index)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        self.disk.stat()
    }
}

/// Builds the root directory.
pub fn build_root_dir(
    quota: Arc<Quota>,
    image: Vmo,
    network: Arc<TcpIp>,
    root_blk: Option<Blk>,
) -> INode {
    let (root_dir, vda): (Arc<dyn Directory>, Option<Blk>) = match (EMBEDDED_ROOT_DISK, root_blk) {
        (Some(image), root_blk) => {
            let root_dir =
                ImageFs::mount_embedded(image).expect("failed to mount the embedded image");
            (root_dir, root_blk)
        }
        (None, Some(blk)) => {
            let vda = blk
                .share(HandleRight::READ)
                .expect("failed to share the root disk");
            let root_dir = ImageFs::mount(&quota, blk).expect("failed to mount the root disk");
            (root_dir, Some(vda))
        }
        (None, None) => (Arc::new(TmpDir::new_root(0o755)), None),
    };

    let devfs = Arc::new(DevFs::new(vda));
    let ftlfs = FtlFs::new(quota, image, network, devfs.clone());
    let mounts = [
        DirEntry::new(b"dev", INode::Dir(devfs)),
        DirEntry::new(b"proc", INode::Dir(Arc::new(ProcFs::new()))),
        DirEntry::new(b"ftl", INode::Dir(Arc::new(ftlfs))),
        DirEntry::new(b"tmp", INode::Dir(Arc::new(TmpDir::new_root(0o1777)))),
    ];

    INode::Dir(Arc::new(RootDir {
        disk: root_dir,
        mounts,
    }))
}
