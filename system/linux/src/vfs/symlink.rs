use alloc::sync::Arc;

use ftl::time::WallTime;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::vfs::Context;
use crate::vfs::FileSystem;

pub trait Symlink: Send + Sync {
    fn fs(&self) -> &dyn FileSystem;
    fn readlink(&self, ctx: Context<'_>) -> Result<Arc<[u8]>, Errno>;
    fn stat(&self) -> Result<Stat, Errno>;

    fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        let _ = (atime, mtime);
        Err(Errno::EROFS)
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let _ = (uid, gid);
        Err(Errno::EROFS)
    }
}
