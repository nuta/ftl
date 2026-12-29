use crate::user::Pod;

/// The common part of `struct linux_dirent` and `struct linux_dirent64`.
#[repr(C, packed)]
pub struct DirentHeader {
    pub d_ino: u64,
    pub d_off: i64,
    pub d_reclen: u16,
}

unsafe impl Pod for DirentHeader {}

pub const DIRENT_ALIGN: usize = align_of::<u64>();

pub const DT_DIR: u8 = 4;
pub const DT_REG: u8 = 8;
pub const DT_LNK: u8 = 10;
