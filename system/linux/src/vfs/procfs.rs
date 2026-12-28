use alloc::sync::Arc;
use alloc::vec::Vec;

use super::devfs::FdDir;
use crate::types::errno::Errno;
use crate::types::limits::PATH_MAX;
use crate::types::sys::stat::S_IFLNK;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::types::sys::statfs::PROCFS_TYPE;
use crate::types::sys::statfs::Statfs;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DirEntry;
use crate::vfs::EmbeddedFile;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;
use crate::vfs::Symlink;
use crate::vfs::addr_as_ino;

/// The contents of `/proc/version`.
const VERSION: &[u8] = concat!("FTL version ", env!("CARGO_PKG_VERSION"), "\n").as_bytes();

const MOUNTS: &[u8] = b"rootfs / rootfs ro 0 0\n\
    devfs /dev devfs rw 0 0\n\
    ftlfs /ftl ftlfs rw 0 0\n\
    proc /proc proc rw 0 0\n";

/// The contents of `/proc/self/cgroup`.
///
/// This is hard-coded since we don't implement cgroups (use our "containers" instead).
const CGROUP: &[u8] = b"0::/\n"; // This is the root cgroup.

/// The proc pseudo file system (`/proc`).
pub struct ProcFs {
    _private: (),
}

impl FileSystem for ProcFs {
    fn statfs(&self) -> Statfs {
        Statfs::new(PROCFS_TYPE)
    }
}

static PROC_FS: ProcFs = ProcFs { _private: () };

impl ProcFs {
    pub fn new() -> MemDir {
        let cgroup = EmbeddedFile::new(CGROUP);
        let mounts = EmbeddedFile::new(MOUNTS);
        let version = EmbeddedFile::new(VERSION);
        let self_dir = MemDir::with_entries(
            &PROC_FS,
            [
                DirEntry::new(b"auxv", INode::File(Arc::new(SelfAuxvFile::new()))),
                DirEntry::new(b"cgroup", INode::File(Arc::new(cgroup))),
                DirEntry::new(b"exe", INode::Symlink(Arc::new(SelfExe::new()))),
                DirEntry::new(b"fd", INode::Dir(Arc::new(FdDir))),
            ],
        );
        MemDir::with_entries(
            &PROC_FS,
            [
                DirEntry::new(b"self", INode::Dir(Arc::new(self_dir))),
                DirEntry::new(b"mounts", INode::File(Arc::new(mounts))),
                DirEntry::new(b"version", INode::File(Arc::new(version))),
            ],
        )
    }
}

/// `/proc/self/exe`.
struct SelfExe {
    _private: (),
}

impl SelfExe {
    pub const fn new() -> Self {
        Self { _private: () }
    }
}

impl Symlink for SelfExe {
    fn fs(&self) -> &dyn FileSystem {
        &PROC_FS
    }

    fn readlink(&self, ctx: Context<'_>) -> Result<Arc<[u8]>, Errno> {
        let Some(thread) = ctx.thread() else {
            return Err(Errno::ENOENT);
        };

        let mut path = Vec::new();
        if path.try_reserve_exact(PATH_MAX).is_err() {
            return Err(Errno::ENOMEM);
        }

        path.resize(PATH_MAX, 0);
        let len = thread.vm().exe().absolute_path(&mut path)?;
        Ok(path[..len - 1].into())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFLNK | 0o777, 0))
    }
}

/// `/proc/self/auxv`.
struct SelfAuxvFile {
    _private: (),
}

impl SelfAuxvFile {
    pub const fn new() -> Self {
        Self { _private: () }
    }
}

impl FileLike for SelfAuxvFile {
    fn fs(&self) -> &dyn FileSystem {
        &PROC_FS
    }

    fn open(&self, ctx: Context<'_>) -> Result<Option<Arc<dyn FileLike>>, Errno> {
        let Some(thread) = ctx.thread() else {
            return Err(Errno::ENOENT);
        };

        let auxv = thread.vm().auxv().clone();
        let ino = addr_as_ino(self);
        Ok(Some(Arc::new(AuxvFile { ino, auxv })))
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFREG | 0o400, 0))
    }
}

/// An opened `/proc/self/auxv`.
struct AuxvFile {
    ino: u64,
    auxv: Arc<[u8]>,
}

impl FileLike for AuxvFile {
    fn fs(&self) -> &dyn FileSystem {
        &PROC_FS
    }

    fn read(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let len = self.auxv.len();
        if offset >= len {
            return Ok(0);
        }

        let n = buf.write(&self.auxv[offset..])?;
        *pos += n;
        Ok(n)
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(self.ino, S_IFREG | 0o400, 0))
    }
}
