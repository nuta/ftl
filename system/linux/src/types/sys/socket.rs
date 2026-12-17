use core::mem::size_of;

use crate::types::c_int;
use crate::types::c_void;
use crate::types::errno::Errno;
use crate::types::sys::fcntl::O_CLOEXEC;
use crate::types::sys::fcntl::O_NONBLOCK;
use crate::types::sys::uio::IoVec;
use crate::user::Pod;
use crate::user::UserPtr;
use crate::user::UserSlice;

pub const SOCK_NONBLOCK: c_int = O_NONBLOCK;
pub const SOCK_CLOEXEC: c_int = O_CLOEXEC;

pub const SHUT_RD: c_int = 0;
pub const SHUT_WR: c_int = 1;
pub const SHUT_RDWR: c_int = 2;

pub const IPPROTO_TCP: c_int = 6;
pub const TCP_NODELAY: c_int = 1;

pub const SOL_SOCKET: c_int = 1;
pub const SO_REUSEADDR: c_int = 2;
pub const SO_ERROR: c_int = 4;
pub const SO_BROADCAST: c_int = 6;
pub const SO_LINGER: c_int = 13;
pub const SO_RCVTIMEO: c_int = 20;

pub const MSG_DONTWAIT: c_int = 0x40;
pub const MSG_NOSIGNAL: c_int = 0x4000;

const AF_INET: u16 = 2;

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
pub struct Linger {
    pub l_onoff: c_int,
    pub l_linger: c_int,
}

unsafe impl Pod for Linger {}

pub enum SockAddr {
    Inet { ip: u32, port: u16 },
}

impl SockAddr {
    pub fn parse(addr: UserSlice<u8>) -> Result<Self, Errno> {
        let addr = addr.read_as::<SockAddrIn>()?;
        if addr.sin_family != AF_INET {
            return Err(Errno::EINVAL);
        }

        Ok(Self::Inet {
            ip: u32::from_be(addr.sin_addr.s_addr),
            port: u16::from_be(addr.sin_port),
        })
    }

    pub fn as_raw(&self) -> SockAddrIn {
        let Self::Inet { ip, port } = self;
        SockAddrIn {
            sin_family: AF_INET,
            sin_port: port.to_be(),
            sin_addr: InAddr { s_addr: ip.to_be() },
            sin_zero: [0; 8],
        }
    }
}

pub fn write_sockaddr(
    addr: UserPtr<SockAddrIn>,
    addr_len: UserPtr<u32>,
    sockaddr_in: &SockAddrIn,
) -> Result<(), Errno> {
    // Truncate the copy length to the user-provided buffer size.
    let buf_len = addr_len.read()?;
    addr.write_partially(sockaddr_in, buf_len as usize)?;

    let sockaddr_len = size_of::<SockAddrIn>() as u32;
    addr_len.write(&sockaddr_len)
}
