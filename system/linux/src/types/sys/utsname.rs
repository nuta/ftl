use crate::user::Pod;

/// Linux hard-codes this length to 65 bytes.
pub const UTSNAME_LEN: usize = 65;

#[repr(C)]
pub struct UtsName {
    pub sysname: [u8; UTSNAME_LEN],
    pub nodename: [u8; UTSNAME_LEN],
    pub release: [u8; UTSNAME_LEN],
    pub version: [u8; UTSNAME_LEN],
    pub machine: [u8; UTSNAME_LEN],
    pub domainname: [u8; UTSNAME_LEN],
}

unsafe impl Pod for UtsName {}
