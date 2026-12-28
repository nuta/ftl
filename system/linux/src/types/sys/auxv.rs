use crate::types::c_ulong;

pub const AT_PHDR: c_ulong = 3;
pub const AT_PHENT: c_ulong = 4;
pub const AT_PHNUM: c_ulong = 5;
pub const AT_PAGESZ: c_ulong = 6;
pub const AT_BASE: c_ulong = 7;
pub const AT_ENTRY: c_ulong = 9;
pub const AT_UID: c_ulong = 11;
pub const AT_EUID: c_ulong = 12;
pub const AT_GID: c_ulong = 13;
pub const AT_EGID: c_ulong = 14;
pub const AT_RANDOM: c_ulong = 25;
pub const AT_EXECFN: c_ulong = 31;
pub const AT_RANDOM_LEN: usize = 16;
