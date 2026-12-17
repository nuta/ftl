use crate::user::Pod;

#[repr(C, packed)]
pub struct Dirent64 {
    pub d_ino: u64,
    pub d_off: i64,
    pub d_reclen: u16,
    pub d_type: u8,
}

unsafe impl Pod for Dirent64 {}

pub const DIRENT64_ALIGN: usize = align_of::<u64>();

pub const DT_DIR: u8 = 4;
pub const DT_REG: u8 = 8;
pub const DT_LNK: u8 = 10;
