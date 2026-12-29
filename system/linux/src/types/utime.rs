use crate::types::sys::time::time_t;
use crate::user::Pod;

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct UTimBuf {
    pub actime: time_t,
    pub modtime: time_t,
}

unsafe impl Pod for UTimBuf {}
