//! The on-disk format of the imagefs filesystem.
use core::ptr;

use crate::types::errno::Errno;

pub const MAGIC: &[u8; 8] = b"IMAGEFS\0";
pub const VERSION: u32 = 1;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct FsHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub num_inodes: u32,
    pub root_ino: u32,
    pub inode_table_off: u64,
    pub image_size: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Inode {
    pub mode: u32,
    pub nlink: u32,
    pub size: u64,
    pub data_off: u64,
    pub mtime: i64,
}

pub const NAME_MAX: usize = 120;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Dirent {
    pub ino: u32,
    pub name_len: u8,
    /// Same as Linux's d_type.
    pub file_type: u8,
    pub reserved: [u8; 2],
    pub name: [u8; NAME_MAX],
}

impl Dirent {
    pub fn name(&self) -> Result<&[u8], Errno> {
        let len = self.name_len as usize;
        if len > NAME_MAX {
            return Err(Errno::EIO);
        }

        Ok(&self.name[..len])
    }
}

pub trait OnDisk: Copy {}

impl OnDisk for FsHeader {}
impl OnDisk for Inode {}
impl OnDisk for Dirent {}

pub fn from_bytes<T: OnDisk>(raw: &[u8]) -> Option<T> {
    if raw.len() < size_of::<T>() {
        return None;
    }

    let value = unsafe { ptr::read_unaligned(raw.as_ptr() as *const T) };
    Some(value)
}
