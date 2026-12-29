use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::cmp::max;
use core::ptr;

use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;
use ftl::time::WallTime;
use ftl::time::WallTimeExt;

use crate::types::errno::Errno;
use crate::types::sys::stat::S_IFDIR;
use crate::types::sys::stat::S_IFLNK;
use crate::types::sys::stat::S_IFREG;
use crate::types::sys::stat::Stat;
use crate::types::sys::statfs::Statfs;
use crate::types::sys::statfs::TMPFS_TYPE;
use crate::types::sys::time::TimeSpec;
use crate::user::Copied;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::DirEntry;
use crate::vfs::DirOffset;
use crate::vfs::Directory;
use crate::vfs::FallocateMode;
use crate::vfs::FileLike;
use crate::vfs::FileLock;
use crate::vfs::FileLockHolder;
use crate::vfs::FileLockMode;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::RenameMode;
use crate::vfs::Symlink;
use crate::vfs::addr_as_ino;
use crate::vfs::rename::RenameAction;
use crate::vfs::rename::RenameLock;
use crate::vfs::rename::is_in_subtree;

struct Times {
    atime: WallTime,
    mtime: WallTime,
    ctime: WallTime,
}

impl Times {
    fn now() -> Self {
        let now = WallTime::now();
        Self {
            atime: now,
            mtime: now,
            ctime: now,
        }
    }

    fn update_mtime(&mut self) {
        let now = WallTime::now();
        self.mtime = now;
        self.ctime = now;
    }

    fn update_ctime(&mut self) {
        self.ctime = WallTime::now();
    }

    fn set(&mut self, atime: Option<WallTime>, mtime: Option<WallTime>) {
        if let Some(atime) = atime {
            self.atime = atime;
        }

        if let Some(mtime) = mtime {
            self.mtime = mtime;
        }

        self.update_ctime();
    }

    fn fill_stat(&self, stat: &mut Stat) {
        let atime = TimeSpec::from_duration(self.atime.since_unix_epoch());
        let mtime = TimeSpec::from_duration(self.mtime.since_unix_epoch());
        let ctime = TimeSpec::from_duration(self.ctime.since_unix_epoch());
        stat.st_atime = atime.tv_sec as i64;
        stat.st_atime_nsec = atime.tv_nsec as i64;
        stat.st_mtime = mtime.tv_sec as i64;
        stat.st_mtime_nsec = mtime.tv_nsec as i64;
        stat.st_ctime = ctime.tv_sec as i64;
        stat.st_ctime_nsec = ctime.tv_nsec as i64;
    }
}

struct FileInner {
    data: Vec<u8>,
    mode: u32,
    uid: u32,
    gid: u32,
    times: Times,
}

pub struct TmpFile {
    fs: Arc<TmpFs>,
    /// A lock to make writes atomic.
    write_lock: Mutex<()>,
    inner: Mutex<FileInner>,
    lock: FileLock,
}

impl TmpFile {
    fn new(fs: Arc<TmpFs>, mode: u32) -> Self {
        Self {
            fs,
            write_lock: Mutex::new(()),
            inner: Mutex::new(FileInner {
                data: Vec::new(),
                mode,
                uid: 0,
                gid: 0,
                times: Times::now(),
            }),
            lock: FileLock::new(),
        }
    }
}

impl FileLike for TmpFile {
    fn fs(&self) -> &dyn FileSystem {
        self.fs.as_ref()
    }

    fn flock(
        &self,
        ctx: Context<'_>,
        holder: &FileLockHolder,
        mode: FileLockMode,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        self.lock.lock(ctx, holder, mode, nonblocking)
    }

    fn funlock(&self, holder: &FileLockHolder) {
        self.lock.unlock(holder);
    }

    fn read(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let mut total = 0;
        loop {
            let inner = self.inner.lock();
            let offset = *pos + total;
            if offset >= inner.data.len() {
                break;
            }

            let copied = buf.try_write(&inner.data[offset..])?;
            drop(inner);

            match copied {
                Copied::All(n) => {
                    total += n;
                    break;
                }
                Copied::UntilFault(n) => {
                    total += n;
                    buf.trigger_page_faults()?;
                }
            }
        }

        *pos += total;
        Ok(total)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        pos: &mut usize,
        append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        let _write_guard = self.write_lock.lock();
        let mut total = 0;
        loop {
            let mut inner = self.inner.lock();
            if append && total == 0 {
                *pos = inner.data.len();
            }

            let offset = *pos + total;
            let Some(end) = offset.checked_add(buf.remaining()) else {
                return Err(Errno::EINVAL);
            };

            // Extend the buffer if it is not large enough.
            let old_len = inner.data.len();
            if old_len < end {
                if inner.data.try_reserve(end - old_len).is_err() {
                    return Err(Errno::ENOMEM);
                }

                inner.data.resize(end, 0);
            }

            let copied = match buf.try_read(&mut inner.data[offset..end]) {
                Ok(copied) => copied,
                Err(error) => {
                    inner.data.truncate(old_len);
                    return Err(error);
                }
            };

            inner.times.update_mtime();
            match copied {
                Copied::All(n) => {
                    total += n;
                    break;
                }
                Copied::UntilFault(n) => {
                    inner.data.truncate(max(old_len, offset + n));
                    total += n;
                }
            }

            drop(inner);
            buf.trigger_page_faults()?;
        }

        *pos += total;
        Ok(total)
    }

    fn truncate(&self, len: usize) -> Result<(), Errno> {
        let _write_guard = self.write_lock.lock();
        let mut inner = self.inner.lock();

        // Reserve memory first to `resize` without panicking.
        let old_len = inner.data.len();
        if old_len < len {
            inner
                .data
                .try_reserve(len - old_len)
                .map_err(|_| Errno::ENOMEM)?;
        }

        inner.data.resize(len, 0);
        inner.times.update_mtime();
        Ok(())
    }

    fn fallocate(&self, end: usize, mode: FallocateMode) -> Result<(), Errno> {
        let _write_guard = self.write_lock.lock();
        let mut inner = self.inner.lock();

        // Reserve memory first to `resize` without panicking.
        let old_len = inner.data.len();
        if old_len < end {
            inner
                .data
                .try_reserve(end - old_len)
                .map_err(|_| Errno::ENOMEM)?;

            if mode == FallocateMode::ExtendSize {
                inner.data.resize(end, 0);
            }
        }

        inner.times.update_mtime();
        Ok(())
    }

    fn is_seekable(&self) -> bool {
        true
    }

    fn size(&self) -> Result<usize, Errno> {
        let inner = self.inner.lock();
        Ok(inner.data.len())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        let inner = self.inner.lock();
        let size = inner.data.len();
        let mut stat = Stat::new(addr_as_ino(self), S_IFREG | inner.mode, size);
        stat.st_uid = inner.uid;
        stat.st_gid = inner.gid;
        inner.times.fill_stat(&mut stat);
        Ok(stat)
    }

    fn chmod(&self, mode: u32) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        inner.mode = mode & 0o7777;
        inner.times.update_ctime();
        Ok(())
    }

    fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        inner.times.set(atime, mtime);
        Ok(())
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        if let Some(uid) = uid {
            inner.uid = uid;
        }

        if let Some(gid) = gid {
            inner.gid = gid;
        }

        inner.times.update_ctime();
        Ok(())
    }

    fn fsync(&self) -> Result<(), Errno> {
        Ok(())
    }
}

struct SymlinkInner {
    uid: u32,
    gid: u32,
    times: Times,
}

pub struct TmpSymlink {
    fs: Arc<TmpFs>,
    target: Arc<[u8]>,
    inner: Mutex<SymlinkInner>,
}

impl TmpSymlink {
    fn new(fs: Arc<TmpFs>, target: &[u8]) -> Self {
        Self {
            fs,
            target: target.into(),
            inner: Mutex::new(SymlinkInner {
                uid: 0,
                gid: 0,
                times: Times::now(),
            }),
        }
    }
}

impl Symlink for TmpSymlink {
    fn fs(&self) -> &dyn FileSystem {
        self.fs.as_ref()
    }

    fn readlink(&self, _ctx: Context<'_>) -> Result<Arc<[u8]>, Errno> {
        Ok(self.target.clone())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        let inner = self.inner.lock();
        let mut stat = Stat::new(addr_as_ino(self), S_IFLNK | 0o777, self.target.len());
        stat.st_uid = inner.uid;
        stat.st_gid = inner.gid;
        inner.times.fill_stat(&mut stat);
        Ok(stat)
    }

    fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        inner.times.set(atime, mtime);
        Ok(())
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        if let Some(uid) = uid {
            inner.uid = uid;
        }

        if let Some(gid) = gid {
            inner.gid = gid;
        }

        inner.times.update_ctime();
        Ok(())
    }
}

/// A list of directory entries, sorted by its ID.
struct EntryList<T> {
    /// Sorted by the ID (`usize`).
    items: Vec<(usize, T)>,
    next_id: usize,
}

impl<T> EntryList<T> {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 0,
        }
    }

    fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().map(|(_, item)| item)
    }

    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn try_push(&mut self, item: T) -> Result<(), Errno> {
        let id = self.next_id;
        if id == usize::MAX {
            return Err(Errno::ENOSPC);
        }

        // Reserve memory first to `push` without panicking.
        self.items.try_reserve(1).map_err(|_| Errno::ENOMEM)?;

        self.items.push((id, item));
        self.next_id += 1;
        Ok(())
    }

    /// Returns the first item at or after `offset`, and the next offset.
    fn readdir_from(&self, offset: DirOffset) -> Option<(&T, DirOffset)> {
        let index = self
            .items
            .partition_point(|(id, _)| *id < offset.as_usize());

        let (id, item) = self.items.get(index)?;
        let next_offset = DirOffset::new(id + 1);
        Some((item, next_offset))
    }

    /// Removes the first item that matches `pred`.
    fn remove<P>(&mut self, pred: P) -> Option<T>
    where
        P: Fn(&T) -> bool,
    {
        let index = self.items.iter().position(|(_, item)| pred(item))?;
        let (_offset, item) = self.items.remove(index);
        Some(item)
    }

    fn find_mut<P>(&mut self, pred: P) -> Option<&mut T>
    where
        P: Fn(&T) -> bool,
    {
        self.items
            .iter_mut()
            .map(|(_, item)| item)
            .find(|item| pred(item))
    }
}

struct DirInner {
    entries: EntryList<DirEntry>,
    mode: u32,
    uid: u32,
    gid: u32,
    times: Times,
    /// Set when the directory is removed by `rmdir` or replaced by `rename`.
    ///
    /// Even if this is `true`, the directory is still reachable from as a
    /// process' working dir, or from an open fd.
    ///
    /// Adding entries to it must fail with `ENOENT`, since the directory is
    /// not reachable anymore.
    removed: bool,
}

impl DirInner {
    fn find(&self, name: &[u8]) -> Option<INode> {
        for entry in self.entries.iter() {
            if *entry.name == *name {
                return Some(entry.inode.clone());
            }
        }

        None
    }

    fn insert(&mut self, name: &[u8], inode: INode) -> Result<(), Errno> {
        let existing = self.entries.find_mut(|entry| *entry.name == *name);
        if let Some(entry) = existing {
            entry.inode = inode;
        } else {
            self.entries.try_push(DirEntry::new(name, inode))?;
        }

        self.times.update_mtime();
        Ok(())
    }

    fn remove(&mut self, name: &[u8]) {
        self.entries.remove(|entry| *entry.name == *name);
        self.times.update_mtime();
    }
}

/// Marks the directory removed. Fails if it is not empty.
fn mark_dir_removed(dir: &Arc<dyn Directory>) -> Result<(), Errno> {
    let dir: &dyn Any = dir.as_ref();
    let Some(dir) = dir.downcast_ref::<TmpDir>() else {
        return Err(Errno::EBUSY);
    };

    let mut inner = dir.inner.lock();
    if !inner.entries.is_empty() {
        return Err(Errno::ENOTEMPTY);
    }

    inner.removed = true;
    Ok(())
}

enum RenameDirs<'a> {
    Same(MutexGuard<'a, DirInner>),
    Different {
        old: MutexGuard<'a, DirInner>,
        dest: MutexGuard<'a, DirInner>,
    },
}

/// Locks two different directories.
fn lock_two_dirs<'a>(
    old_dir: &'a TmpDir,
    dest_dir: &'a TmpDir,
) -> Result<(MutexGuard<'a, DirInner>, MutexGuard<'a, DirInner>), Errno> {
    // Lock order: the parent then the child (the same order as rmdir).
    if dest_dir.has_descendant_dir(old_dir)? {
        let dest = dest_dir.inner.lock();
        let old = old_dir.inner.lock();
        Ok((old, dest))
    } else {
        let old = old_dir.inner.lock();
        let dest = dest_dir.inner.lock();
        Ok((old, dest))
    }
}

impl<'a> RenameDirs<'a> {
    fn lock(old_dir: &'a TmpDir, dest_dir: &'a TmpDir) -> Result<Self, Errno> {
        let dirs = if ptr::eq(old_dir, dest_dir) {
            RenameDirs::Same(old_dir.inner.lock())
        } else {
            let (old, dest) = lock_two_dirs(old_dir, dest_dir)?;
            RenameDirs::Different { old, dest }
        };

        Ok(dirs)
    }

    fn old(&mut self) -> &mut DirInner {
        match self {
            RenameDirs::Same(inner) => inner,
            RenameDirs::Different { old, .. } => old,
        }
    }

    fn dest(&mut self) -> &mut DirInner {
        match self {
            RenameDirs::Same(inner) => inner,
            RenameDirs::Different { dest, .. } => dest,
        }
    }
}

pub struct TmpFs {
    rename_lock: RenameLock,
}

impl FileSystem for TmpFs {
    fn statfs(&self) -> Statfs {
        Statfs::new(TMPFS_TYPE)
    }
}

pub struct TmpDir {
    fs: Arc<TmpFs>,
    inner: Mutex<DirInner>,
    lock: FileLock,
}

impl TmpDir {
    pub fn new_root(mode: u32) -> Self {
        let fs = TmpFs {
            rename_lock: RenameLock::new(),
        };

        Self::new(Arc::new(fs), mode)
    }

    fn new_child(&self, mode: u32) -> Self {
        Self::new(self.fs.clone(), mode)
    }

    fn new(fs: Arc<TmpFs>, mode: u32) -> Self {
        Self {
            fs,
            inner: Mutex::new(DirInner {
                entries: EntryList::new(),
                mode,
                uid: 0,
                gid: 0,
                times: Times::now(),
                removed: false,
            }),
            lock: FileLock::new(),
        }
    }

    pub fn add(&self, name: &[u8], inode: INode) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        if inner.removed {
            return Err(Errno::ENOENT);
        }

        for entry in inner.entries.iter() {
            if *entry.name == *name {
                return Err(Errno::EEXIST);
            }
        }

        inner.entries.try_push(DirEntry::new(name, inode))?;
        inner.times.update_mtime();
        Ok(())
    }

    fn has_descendant_dir(&self, dir: &TmpDir) -> Result<bool, Errno> {
        let mut offset = DirOffset::new(0);
        while let Some((entry, next)) = self.readdir(offset)? {
            if let INode::Dir(child) = entry.inode
                && is_in_subtree(child, dir)?
            {
                return Ok(true);
            }

            offset = next;
        }

        Ok(false)
    }
}

impl Directory for TmpDir {
    fn fs(&self) -> &dyn FileSystem {
        self.fs.as_ref()
    }

    fn rename(
        &self,
        old_name: &[u8],
        dest_dir: &dyn Directory,
        new_name: &[u8],
        mode: RenameMode,
    ) -> Result<(), Errno> {
        let guard = self
            .fs
            .rename_lock
            .lock(self, old_name, dest_dir, new_name, mode)?;

        // Cast to TmpDir. This should not fail, since renameat2 checks if
        // both src/dest dirs are in the same file system.
        let Some(dest_dir) = (dest_dir as &dyn Any).downcast_ref::<TmpDir>() else {
            return Err(Errno::EXDEV);
        };

        // Lock the source and dest dirs.
        let mut dirs = RenameDirs::lock(self, dest_dir)?;

        if dirs.dest().removed {
            return Err(Errno::ENOENT);
        }

        // Look up src/dst paths again under the dir locks. They may have been
        // deleted or created since RenameLock::lock looked them up.
        let Some(src) = dirs.old().find(old_name) else {
            return Err(Errno::ENOENT);
        };

        // The existing inode at the destination path. None if it is missing.
        let dst = dirs.dest().find(new_name);

        guard.commit(src, dst, |action| {
            match action {
                RenameAction::Move { src, existing } => {
                    if let Some(INode::Dir(replaced_dir)) = &existing {
                        // When moving a directory, remove the destination first.
                        mark_dir_removed(replaced_dir)?;
                    }

                    dirs.dest().insert(new_name, src)?;
                    dirs.old().remove(old_name);
                }
                RenameAction::Exchange { src, dst } => {
                    dirs.old().insert(old_name, dst)?;
                    dirs.dest().insert(new_name, src)?;
                }
            }

            Ok(())
        })
    }

    fn flock(
        &self,
        ctx: Context<'_>,
        holder: &FileLockHolder,
        mode: FileLockMode,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        self.lock.lock(ctx, holder, mode, nonblocking)
    }

    fn funlock(&self, holder: &FileLockHolder) {
        self.lock.unlock(holder);
    }

    fn lookup(&self, name: &[u8]) -> Result<INode, Errno> {
        let inner = self.inner.lock();
        for entry in inner.entries.iter() {
            if *entry.name == *name {
                return Ok(entry.inode.clone());
            }
        }

        Err(Errno::ENOENT)
    }

    fn readdir(&self, offset: DirOffset) -> Result<Option<(DirEntry, DirOffset)>, Errno> {
        let inner = self.inner.lock();
        let Some((entry, next_offset)) = inner.entries.readdir_from(offset) else {
            return Ok(None);
        };

        Ok(Some((entry.clone(), next_offset)))
    }

    fn create(&self, name: &[u8], mode: u32) -> Result<Arc<dyn FileLike>, Errno> {
        let new_file = Arc::new(TmpFile::new(self.fs.clone(), mode));
        self.add(name, INode::File(new_file.clone()))?;
        Ok(new_file)
    }

    fn mkdir(&self, name: &[u8], mode: u32) -> Result<(), Errno> {
        let new_dir = self.new_child(mode);
        self.add(name, INode::Dir(Arc::new(new_dir)))
    }

    fn link(&self, name: &[u8], inode: INode) -> Result<(), Errno> {
        self.add(name, inode)
    }

    fn symlink(&self, name: &[u8], target: &[u8]) -> Result<(), Errno> {
        let new_symlink = TmpSymlink::new(self.fs.clone(), target);
        self.add(name, INode::Symlink(Arc::new(new_symlink)))
    }

    fn unlink(&self, name: &[u8]) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        let Some(entry) = inner.entries.iter().find(|entry| *entry.name == *name) else {
            return Err(Errno::ENOENT);
        };

        if let INode::Dir(_) = entry.inode {
            return Err(Errno::EISDIR);
        }

        inner.entries.remove(|entry| *entry.name == *name);
        inner.times.update_mtime();
        Ok(())
    }

    fn stat(&self) -> Result<Stat, Errno> {
        let inner = self.inner.lock();
        let mut stat = Stat::new(addr_as_ino(self), S_IFDIR | inner.mode, 0);
        stat.st_uid = inner.uid;
        stat.st_gid = inner.gid;
        inner.times.fill_stat(&mut stat);
        Ok(stat)
    }

    fn chmod(&self, mode: u32) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        inner.mode = mode & 0o7777;
        inner.times.update_ctime();
        Ok(())
    }

    fn set_times(&self, atime: Option<WallTime>, mtime: Option<WallTime>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        inner.times.set(atime, mtime);
        Ok(())
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        if let Some(uid) = uid {
            inner.uid = uid;
        }

        if let Some(gid) = gid {
            inner.gid = gid;
        }

        inner.times.update_ctime();
        Ok(())
    }

    fn fsync(&self) -> Result<(), Errno> {
        Ok(())
    }

    fn rmdir(&self, name: &[u8]) -> Result<(), Errno> {
        let mut inner = self.inner.lock();
        let Some(inode) = inner.find(name) else {
            return Err(Errno::ENOENT);
        };

        let INode::Dir(dir) = inode else {
            return Err(Errno::ENOTDIR);
        };

        mark_dir_removed(&dir)?;
        inner.remove(name);
        Ok(())
    }
}
