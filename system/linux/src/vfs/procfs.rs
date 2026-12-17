use alloc::sync::Arc;
use core::cmp::min;

use crate::types::errno::Errno;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::vfs::Context;
use crate::vfs::DirEntry;
use crate::vfs::EmbeddedFile;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::MemDir;
use crate::vfs::addr_as_ino;

/// The contents of `/proc/version`.
const VERSION: &[u8] = concat!("FTL version ", env!("CARGO_PKG_VERSION"), "\n").as_bytes();

const MOUNTS: &[u8] = b"rootfs / rootfs ro 0 0\n\
    devfs /dev devfs rw 0 0\n\
    ftlfs /ftl ftlfs rw 0 0\n\
    proc /proc proc rw 0 0\n";

/// The proc pseudo file system (`/proc`).
pub struct ProcFs {
    _private: (),
}

impl FileSystem for ProcFs {}

static PROC_FS: ProcFs = ProcFs { _private: () };

impl ProcFs {
    pub fn new() -> MemDir {
        let mounts = EmbeddedFile::new(MOUNTS);
        let version = EmbeddedFile::new(VERSION);
        let self_dir = MemDir::with_entries(
            &PROC_FS,
            [DirEntry::new(
                b"auxv",
                INode::File(Arc::new(SelfAuxvFile::new())),
            )],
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
        buf: &mut [u8],
        pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let offset = *pos;
        let len = self.auxv.len();
        if offset >= len {
            return Ok(0);
        }

        let copy_len = min(buf.len(), len - offset);
        buf[..copy_len].copy_from_slice(&self.auxv[offset..offset + copy_len]);
        *pos += copy_len;
        Ok(copy_len)
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(self.ino, S_IFREG | 0o400, 0))
    }
}
