use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::types::errno::Errno;
use crate::vfs::Context;
use crate::vfs::INode;

pub const MAX_FOLLOWS: u8 = 16;

/// A resolved path component, called a "path node", or "pnode".
///
/// For example, when you open `/home/user/hello.txt`, each path component,
/// `/home`, `user`, and `hello.txt`, has a separate pnode.
///
/// This is for fast path traversal, and to make `..` stable, even after the
/// parent directory is renamed.
pub struct PathNode {
    /// The parent pnode (that is "..").
    parent_dir: Option<Arc<PathNode>>,
    name: Vec<u8>,
    inode: INode,
    // TODO: Cache child pnodes to avoid creating new ones on each lookup,
    // but ... how should we invalidate them?
}

impl PathNode {
    pub fn root_dir(root_dir: INode) -> Arc<Self> {
        Arc::new(Self {
            parent_dir: None,
            name: Vec::new(),
            inode: root_dir,
        })
    }

    pub fn inode(&self) -> &INode {
        &self.inode
    }

    pub fn new(parent_dir: Arc<Self>, name: &[u8], inode: INode) -> Arc<Self> {
        Arc::new(Self {
            parent_dir: Some(parent_dir),
            name: name.into(),
            inode,
        })
    }

    fn traverse_to_root_dir(self: &Arc<Self>) -> Arc<Self> {
        let mut current = self;
        while let Some(parent) = &current.parent_dir {
            current = parent;
        }

        current.clone()
    }

    /// Resolves a path relative to this pnode.
    pub fn lookup(self: &Arc<Self>, path: &[u8]) -> Result<Arc<Self>, Errno> {
        let mut num_follows = 0;
        self.lookup_with(path, true, &mut num_follows)
    }

    pub fn lookup_with(
        self: &Arc<Self>,
        path: &[u8],
        follow: bool,
        num_follows: &mut u8,
    ) -> Result<Arc<Self>, Errno> {
        let mut current = if path.starts_with(b"/") {
            self.traverse_to_root_dir()
        } else {
            self.clone()
        };

        let mut names = path.split(|&b| b == b'/').peekable();
        while let Some(name) = names.next() {
            // Are we in a directory?
            let INode::Dir(dir) = &current.inode else {
                return Err(Errno::ENOTDIR);
            };

            // Skip the empty name (e.g. "/foo//bar") or the current directory
            // (e.g. "/foo/.").
            if name.is_empty() || name == b"." {
                continue;
            }

            // Go to the parent directory.
            if name == b".." {
                // If None (the root directory), stay at the root. "/../etc"
                // is still valid and resolves to "/etc".
                if let Some(parent) = &current.parent_dir {
                    current = parent.clone();
                }

                continue;
            }

            // Look up the next path component.
            let inode = dir.lookup(name)?;
            let is_last = names.peek().is_none();
            if let INode::Symlink(symlink) = &inode
                && (follow || !is_last)
            {
                if *num_follows >= MAX_FOLLOWS {
                    return Err(Errno::ELOOP);
                }

                *num_follows += 1;
                let target = symlink.readlink(Context::System)?;
                current = current.lookup_with(&target, true, num_follows)?;
                continue;
            }

            current = PathNode::new(current, name, inode);
        }

        Ok(current)
    }

    pub fn lookup_parent<'a>(
        self: &Arc<Self>,
        path: &'a [u8],
        num_follows: &mut u8,
    ) -> Result<(Arc<Self>, &'a [u8]), Errno> {
        let Some(slash) = path.iter().rposition(|&b| b == b'/') else {
            let parent = self.lookup_with(b".", true, num_follows)?;
            return Ok((parent, path));
        };

        // "/path/to/file.txt" => parent="/path/to/", name="file.txt"
        let parent_path = &path[..slash + 1];
        let name = &path[slash + 1..];
        let parent = self.lookup_with(parent_path, true, num_follows)?;
        Ok((parent, name))
    }

    /// Writes the absolute path to `buf`.
    pub fn absolute_path(&self, buf: &mut [u8]) -> Result<usize, Errno> {
        // The root directory.
        if self.parent_dir.is_none() {
            let path = b"/\0";
            if path.len() > buf.len() {
                return Err(Errno::ERANGE);
            }

            buf[..path.len()].copy_from_slice(path);
            return Ok(path.len());
        }

        // Calculate the total length of the path.
        let mut len = 1;
        let mut current = self;
        while let Some(parent) = &current.parent_dir {
            // The name + the slash.
            len += current.name.len() + 1;
            current = parent;
        }

        if len > buf.len() {
            return Err(Errno::ERANGE);
        }

        // Write the null terminator.
        let mut end = len - 1;
        buf[end] = 0;

        // Write path components, from the end to the start.
        let mut current = self;
        while let Some(parent) = &current.parent_dir {
            let start = end - current.name.len();
            buf[start..end].copy_from_slice(&current.name);
            buf[start - 1] = b'/';
            end = start - 1;
            current = parent;
        }

        Ok(len)
    }
}
