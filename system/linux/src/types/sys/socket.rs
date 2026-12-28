use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::min;
use core::mem::size_of;

use ftl::warn;

use crate::types::c_int;
use crate::types::c_unsigned;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::O_CLOEXEC;
use crate::types::sys::fcntl::O_NONBLOCK;
use crate::types::sys::uio::IoVec;
use crate::user::Pod;
use crate::user::UserPtr;
use crate::user::UserSlice;

pub const AF_UNIX: c_int = 1;
pub const AF_INET: c_int = 2;

pub const SOCK_STREAM: c_int = 1;
pub const SOCK_DGRAM: c_int = 2;
pub const SOCK_SEQPACKET: c_int = 5;
pub const SOCK_NONBLOCK: c_int = O_NONBLOCK;
pub const SOCK_CLOEXEC: c_int = O_CLOEXEC;

pub const SHUT_RD: c_int = 0;
pub const SHUT_WR: c_int = 1;
pub const SHUT_RDWR: c_int = 2;

pub const IPPROTO_IP: c_int = 0;
pub const IPPROTO_TCP: c_int = 6;
pub const IPPROTO_UDP: c_int = 17;
pub const TCP_NODELAY: c_int = 1;
pub const TCP_CORK: c_int = 3;
pub const TCP_KEEPIDLE: c_int = 4;
pub const TCP_KEEPINTVL: c_int = 5;
pub const TCP_KEEPCNT: c_int = 6;
pub const TCP_QUICKACK: c_int = 12;
pub const TCP_USER_TIMEOUT: c_int = 18;

pub const IP_TOS: c_int = 1;
pub const IP_TTL: c_int = 2;
pub const IP_MTU_DISCOVER: c_int = 10;
pub const IP_RECVERR: c_int = 11;

pub const SOL_SOCKET: c_int = 1;
pub const SO_REUSEADDR: c_int = 2;
pub const SO_TYPE: c_int = 3;
pub const SO_ERROR: c_int = 4;
pub const SO_BROADCAST: c_int = 6;
pub const SO_SNDBUF: c_int = 7;
pub const SO_RCVBUF: c_int = 8;
pub const SO_KEEPALIVE: c_int = 9;
pub const SO_LINGER: c_int = 13;
pub const SO_REUSEPORT: c_int = 15;
pub const SO_RCVTIMEO: c_int = 20;
pub const SO_PROTOCOL: c_int = 38;
pub const SO_DOMAIN: c_int = 39;

pub const MSG_PEEK: c_int = 0x2;
pub const MSG_TRUNC: c_int = 0x20;
pub const MSG_DONTWAIT: c_int = 0x40;
pub const MSG_NOSIGNAL: c_int = 0x4000;

const SOCKADDR_UN_LEN: usize = 110;

#[derive(Clone, Copy)]
#[repr(C)]
struct InAddr {
    s_addr: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct SockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: InAddr,
    sin_zero: [u8; 8],
}

unsafe impl Pod for SockAddrIn {}

/// `struct sockaddr`
#[derive(Clone, Copy)]
#[repr(C)]
pub struct SockAddrRaw {
    sa_family: u16,
    sa_data: [u8; 14],
}

unsafe impl Pod for SockAddrRaw {}

#[derive(Clone, Copy)]
#[repr(C)]
struct SockAddrUn {
    sun_family: u16,
    sun_path: [u8; SOCKADDR_UN_LEN - size_of::<u16>()],
}

unsafe impl Pod for SockAddrUn {}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct MsgHdr {
    pub msg_name: *mut u8,
    pub msg_namelen: u32,
    pub msg_iov: *const IoVec,
    pub msg_iovlen: usize,
    pub msg_control: *mut c_void,
    pub msg_controllen: usize,
    pub msg_flags: c_int,
}

unsafe impl Pod for MsgHdr {}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct MmsgHdr {
    pub msg_hdr: MsgHdr,
    pub msg_len: c_unsigned,
}

unsafe impl Pod for MmsgHdr {}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Linger {
    pub l_onoff: c_int,
    pub l_linger: c_int,
}

unsafe impl Pod for Linger {}

pub enum SockAddr {
    Inet { ip: u32, port: u16 },
    Unix { path: Arc<[u8]> },
}

impl SockAddr {
    pub fn parse(addr: UserSlice<u8>) -> Result<Self, Errno> {
        let family = u16::from_ne_bytes(addr.read_as::<[u8; 2]>()?);
        if family == AF_UNIX as u16 {
            return Self::parse_unix(addr);
        }

        let addr = addr.read_as::<SockAddrIn>()?;
        if addr.sin_family != AF_INET as u16 {
            return Err(Errno::EINVAL);
        }

        Ok(Self::Inet {
            ip: u32::from_be(addr.sin_addr.s_addr),
            port: u16::from_be(addr.sin_port),
        })
    }

    fn parse_unix(addr: UserSlice<u8>) -> Result<Self, Errno> {
        if addr.len() > SOCKADDR_UN_LEN {
            return Err(Errno::EINVAL);
        }

        let bytes = addr.read_to_vec()?;
        let mut path = Vec::new();

        // sun_path is a NUL-terminated string, after sun_family (u16).
        let path_slice = &bytes[size_of::<u16>()..];
        if path_slice.len() > 1 && path_slice[0] == 0 {
            warn!("abstract unix socket addresses are not supported");
            return Err(Errno::EINVAL);
        }

        for &b in path_slice {
            if b == 0 {
                break;
            }

            path.push(b);
        }

        if path.is_empty() {
            return Err(Errno::EINVAL);
        }

        Ok(Self::Unix { path: path.into() })
    }

    /// Writes this to `addr`, up to `buf_len` bytes. Returns the length of
    /// this `SockAddr` (not the bytes written to `addr`).
    pub fn write_to(&self, addr: usize, buf_len: usize) -> Result<usize, Errno> {
        match self {
            Self::Inet { ip, port } => {
                let raw = SockAddrIn {
                    sin_family: AF_INET as u16,
                    sin_port: port.to_be(),
                    sin_addr: InAddr { s_addr: ip.to_be() },
                    sin_zero: [0; 8],
                };

                UserPtr::<SockAddrIn>::new(addr).write_partially(&raw, buf_len)?;
                Ok(size_of::<SockAddrIn>())
            }
            Self::Unix { path } => {
                let mut raw = SockAddrUn {
                    sun_family: AF_UNIX as u16,
                    sun_path: [0; SOCKADDR_UN_LEN - size_of::<u16>()],
                };

                raw.sun_path[..path.len()].copy_from_slice(path);

                let addr_len = if path.is_empty() {
                    // An unnamed address. `sun_family` only.
                    size_of::<u16>()
                } else {
                    // A named address. `sun_family` + path + NUL terminator.
                    min(size_of::<u16>() + path.len() + 1, SOCKADDR_UN_LEN)
                };

                let copy_len = min(buf_len, addr_len);
                UserPtr::<SockAddrUn>::new(addr).write_partially(&raw, copy_len)?;
                Ok(addr_len)
            }
        }
    }
}

pub fn write_sockaddr(
    addr: UserPtr<SockAddrRaw>,
    addr_len: UserPtr<u32>,
    sockaddr: &SockAddr,
) -> Result<(), Errno> {
    // Truncate the copy length to the user-provided buffer size.
    let buf_len = addr_len.read()?;
    let len = sockaddr.write_to(addr.addr(), buf_len as usize)?;
    addr_len.write(&(len as u32))
}
