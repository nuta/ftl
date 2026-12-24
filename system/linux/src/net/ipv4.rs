use core::mem::size_of;
use core::net::Ipv4Addr;

#[repr(C, packed)]
pub struct Ipv4Header {
    pub version_ihl: u8,
    pub dscp_ecn: u8,
    pub total_len: u16,
    pub id: u16,
    pub flags_and_frag: u16,
    pub ttl: u8,
    pub protocol: u8,
    pub checksum: u16,
    pub src_ip: u32,
    pub dst_ip: u32,
}

pub const IPV4_HEADER_LEN: usize = size_of::<Ipv4Header>();

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub ip: u32,
    pub port: u16,
}

impl Endpoint {
    pub fn new_remote(ip: u32, port: u16) -> Self {
        // Linux treats 0.0.0.0 as localhost.
        let ip = if ip == Ipv4Addr::UNSPECIFIED.to_bits() {
            Ipv4Addr::LOCALHOST.to_bits()
        } else {
            ip
        };

        Self { ip, port }
    }
}
