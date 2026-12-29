use crate::types::c_int;
use crate::types::size_t;
use crate::user::Pod;

pub const RWF_HIPRI: c_int = 0x01;
pub const RWF_DSYNC: c_int = 0x02;
pub const RWF_SYNC: c_int = 0x04;
pub const RWF_NOWAIT: c_int = 0x08;
pub const RWF_APPEND: c_int = 0x10;
pub const RWF_NOAPPEND: c_int = 0x20;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct IoVec {
    pub iov_base: usize,
    pub iov_len: size_t,
}

unsafe impl Pod for IoVec {}
