use alloc::sync::Arc;

use ftl::time::WallTime;

use crate::types::errno::Errno;
use crate::types::sys::stat::Stat;
use crate::vfs::Directory;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::Symlink;

#[derive(Clone)]
pub enum INode {
    Dir(Arc<dyn Directory>),
    File(Arc<dyn FileLike>),
    Symlink(Arc<dyn Symlink>),
}

impl INode {
    pub fn fs(&self) -> &dyn FileSystem {
        match self {
            INode::Dir(dir) => dir.fs(),
            INode::File(file) => file.fs(),
            INode::Symlink(symlink) => symlink.fs(),
        }
    }

    pub fn stat(&self) -> Result<Stat, Errno> {
        match self {
            INode::Dir(dir) => dir.stat(),
            INode::File(file) => file.stat(),
            INode::Symlink(symlink) => symlink.stat(),
        }
    }

    pub fn chmod(&self, mode: u32) -> Result<(), Errno> {
        match self {
            INode::Dir(dir) => dir.chmod(mode),
            INode::File(file) => file.chmod(mode),
            INode::Symlink(_) => Err(Errno::ENOTSUP),
        }
    }

    pub fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        match self {
            INode::Dir(dir) => dir.set_times(atime, mtime),
            INode::File(file) => file.set_times(atime, mtime),
            INode::Symlink(symlink) => symlink.set_times(atime, mtime),
        }
    }

    pub fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        match self {
            INode::Dir(dir) => dir.chown(uid, gid),
            INode::File(file) => file.chown(uid, gid),
            INode::Symlink(symlink) => symlink.chown(uid, gid),
        }
    }
}
