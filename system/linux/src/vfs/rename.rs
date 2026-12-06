use alloc::sync::Arc;
use alloc::vec;
use core::ptr;

use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;

use crate::types::errno::Errno;
use crate::vfs::DirOffset;
use crate::vfs::Directory;
use crate::vfs::INode;
use crate::vfs::RenameMode;

fn is_same_inode(a: &INode, b: &INode) -> bool {
    match (a, b) {
        (INode::Dir(a), INode::Dir(b)) => Arc::ptr_eq(a, b),
        (INode::File(a), INode::File(b)) => Arc::ptr_eq(a, b),
        (INode::Symlink(a), INode::Symlink(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Returns true if `dir` is `ancestor` or one of its descendants.
///
/// TODO: Add a `parent` field to Directory to do this in O(|depth|).
pub fn is_in_subtree(ancestor: Arc<dyn Directory>, dir: &dyn Directory) -> Result<bool, Errno> {
    let mut stack = vec![ancestor];
    while let Some(current) = stack.pop() {
        if ptr::addr_eq(current.as_ref(), dir) {
            return Ok(true);
        }

        let mut offset = DirOffset::new(0);
        while let Some((entry, next)) = current.readdir(offset)? {
            if let INode::Dir(child) = entry.inode {
                stack.push(child);
            }

            offset = next;
        }
    }

    Ok(false)
}

pub struct RenameLock {
    mutex: Mutex<()>,
}

impl RenameLock {
    pub fn new() -> Self {
        Self {
            mutex: Mutex::new(()),
        }
    }

    /// Takes the rename lock, and checks that no directory moves into its own
    /// subtree.
    pub fn lock(
        &self,
        old_dir: &dyn Directory,
        old_name: &[u8],
        dest_dir: &dyn Directory,
        new_name: &[u8],
        mode: RenameMode,
    ) -> Result<RenameGuard<'_>, Errno> {
        let guard = self.mutex.lock();
        let src = old_dir.lookup(old_name)?;
        let dst = match dest_dir.lookup(new_name) {
            Ok(inode) => Some(inode),
            Err(Errno::ENOENT) => None,
            Err(err) => return Err(err),
        };

        // Reject if it moves a directory into itself or its subdirectory,
        // e.g. `rename("a", "a/b")`.
        if let INode::Dir(src_dir) = src
            && is_in_subtree(src_dir, dest_dir)?
        {
            return Err(Errno::EINVAL);
        }

        // The destination contains the source, e.g. `rename("a/b", "a")`.
        if let Some(INode::Dir(dst_dir)) = dst
            && is_in_subtree(dst_dir, old_dir)?
        {
            if mode == RenameMode::Exchange {
                return Err(Errno::EINVAL);
            } else {
                return Err(Errno::ENOTEMPTY);
            }
        }

        Ok(RenameGuard {
            _guard: guard,
            mode,
        })
    }
}

pub enum RenameAction {
    /// Move `src` to the destination. Replace `replaced` if it is `Some`.
    Move { src: INode, existing: Option<INode> },
    /// Swap `src` and `dst`.
    Exchange { src: INode, dst: INode },
}

pub struct RenameGuard<'a> {
    _guard: MutexGuard<'a, ()>,
    mode: RenameMode,
}

impl RenameGuard<'_> {
    /// Determines if we need to rename `src` to `dst`, and if so, calls `f`.
    ///
    /// If `dst` is `Some`, there is an entry in the destination path and needs
    /// to be replaced.
    pub fn commit<F>(self, src: INode, dst: Option<INode>, f: F) -> Result<(), Errno>
    where
        F: FnOnce(RenameAction) -> Result<(), Errno>,
    {
        let Some(dst) = dst else {
            if self.mode == RenameMode::Exchange {
                return Err(Errno::ENOENT);
            }

            return f(RenameAction::Move {
                src,
                existing: None,
            });
        };

        if self.mode == RenameMode::NoReplace {
            return Err(Errno::EEXIST);
        }

        // Do nothing if both point to the same inode.
        if is_same_inode(&src, &dst) {
            return Ok(());
        }

        // Exchange can swap any types.
        if self.mode == RenameMode::Exchange {
            return f(RenameAction::Exchange { src, dst });
        }

        match (&src, &dst) {
            (INode::Dir(_), INode::Dir(_)) => {}
            // A directory can only replace a directory.
            (INode::Dir(_), _) => return Err(Errno::ENOTDIR),
            // A non-directory entries can only replace non-directory one.
            (_, INode::Dir(_)) => return Err(Errno::EISDIR),
            _ => {}
        }

        f(RenameAction::Move {
            src,
            existing: Some(dst),
        })
    }
}
