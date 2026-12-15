use crate::types::size_t;
use crate::user::Pod;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct IoVec {
    pub iov_base: usize,
    pub iov_len: size_t,
}

unsafe impl Pod for IoVec {}
