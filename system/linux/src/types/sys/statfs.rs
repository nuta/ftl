use crate::user::Pod;
use crate::vm::PAGE_SIZE;

// File system types in Linux.
pub const ANONFS_TYPE: i64 = 0x09041934;
pub const PROCFS_TYPE: i64 = 0x9fa0;
pub const TMPFS_TYPE: i64 = 0x01021994;

pub const ST_RDONLY: i64 = 0x1;
pub const ST_VALID: i64 = 0x20;

const NAME_MAX: i64 = 255;

#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct Statfs {
    pub f_type: i64,
    pub f_bsize: i64,
    pub f_blocks: u64,
    pub f_bfree: u64,
    pub f_bavail: u64,
    pub f_files: u64,
    pub f_ffree: u64,
    pub f_fsid: [i32; 2],
    pub f_namelen: i64,
    pub f_frsize: i64,
    pub f_flags: i64,
    pub f_spare: [i64; 4],
}

unsafe impl Pod for Statfs {}

impl Statfs {
    pub fn new(fs_type: i64) -> Self {
        Self {
            f_type: fs_type,
            f_bsize: PAGE_SIZE as i64,
            f_namelen: NAME_MAX,
            f_frsize: PAGE_SIZE as i64,
            f_flags: ST_VALID,
            ..Default::default()
        }
    }
}
