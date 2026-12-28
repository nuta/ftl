use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem::offset_of;
use core::net::Ipv4Addr;
use core::net::SocketAddrV4;

use ftl::mutex::Mutex;
use ftl::net::Nic;
use ftl::poll::Poll;
use ftl::time::MonoTime;
use ftl::trace;
use ftl_types::error::ErrorCode;
use ftl_types::nic::IP_PROTO_TCP;
use ftl_types::nic::IP_PROTO_UDP;
use ftl_types::nic::PROTO_ANY;
use ftl_types::nic::PROTO_IPV4;
use ftl_types::nic::PROTO_TCP;
use ftl_types::nic::PROTO_UDP;
use ftl_types::nic::RouteRule;
use hashbrown::HashMap;

use super::ipv4::Endpoint;
use super::ipv4::Ipv4Header;
use super::tcp::HeaderBuilder;
use super::tcp::Segment;
use super::tcp::TcpConn;
use super::tcp::TcpFlags;
use super::tcp::TcpListener;
use super::tcp::TcpListenerMap;
use super::tcp::TcpPacketInfo;
use super::tcp::TcpSocket;
use super::udp::HeaderBuilder as UdpHeaderBuilder;
use super::udp::RxQueue;
use super::udp::UdpPacketInfo;
use super::udp::UdpPortMap;
use super::udp::UdpSocket;
use crate::types::errno::Errno;
use crate::types::sys::socket::SockAddr;
use crate::wait_queue::WaitQueue;

const RX_HEADER_LEN: usize = 128;
const RX_PAYLOAD_LEN: usize = 2048;
pub const INIT_PORT_MIN: u16 = 49152;
pub const INIT_PORT_MAX: u16 = 50175;
pub const CONTAINER_PORT_LEN: u16 = 1024;
const CONTAINER_PORT_START: u16 = 10000;

/// Options of a TCP socket to bind a port.
#[derive(Clone, Copy, Default)]
pub struct BindOptions {
    /// `SO_REUSEPORT`.
    pub reuse_port: bool,
    /// `SO_REUSEADDR`.
    pub reuse_addr: bool,
}

/// Creates a virtual NIC, and route all TX packets to `pnic`.
fn create_nic(pnic: &Nic) -> Result<Nic, ErrorCode> {
    let nic = Nic::create_virtual()?;

    // Route all packets from the virtual NIC to `pnic`. This is so-called
    // "default route".
    let rule = RouteRule::new(PROTO_ANY, 1, u16::MAX);
    nic.bind(&rule, pnic)?;

    // Route 127.0.0.1 back to the NIC itself.
    let loopback_rule = RouteRule {
        protocols: PROTO_ANY,
        prefix_len: 32,
        port_min: 1,
        port_max: u16::MAX,
        ip: Ipv4Addr::LOCALHOST.to_bits(),
        src_ip: Ipv4Addr::LOCALHOST.to_bits(),
    };
    nic.bind(&loopback_rule, &nic)?;

    Ok(nic)
}

/// Creates a virtual NIC for the host system.
///
/// - Route all TX packets to `pnic`.
/// - Route RX packets with destination port in [port_min, port_max] received
///   by `pnic`, to the new virtual NIC.
pub fn create_init_nic(pnic: &Nic, port_min: u16, port_max: u16) -> Result<Nic, ErrorCode> {
    let nic = create_nic(pnic)?;

    // Route all [port_min, port_max] destinated packets to `pnic`. This is for
    // ephemeral ports.
    let rule = RouteRule::new(PROTO_ANY, port_min, port_max);

    pnic.bind(&rule, &nic)?;

    Ok(nic)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TcpConnKey {
    local_port: u16,
    remote: Endpoint,
}

impl TcpConnKey {
    fn new(local_port: u16, remote: Endpoint) -> Self {
        Self { local_port, remote }
    }
}

pub struct BindGuard {
    ip: Ipv4Addr,
    pnic: Option<Arc<Nic>>,
    rule: RouteRule,
}

impl BindGuard {
    pub fn ip(&self) -> Ipv4Addr {
        self.ip
    }

    pub fn port(&self) -> u16 {
        self.rule.port_min
    }

    pub fn local_addr(&self) -> SockAddr {
        SockAddr::Inet {
            ip: self.ip.to_bits(),
            port: self.port(),
        }
    }

    pub fn accepts(&self, ip: u32) -> bool {
        self.ip.is_unspecified() || self.ip.to_bits() == ip
    }
}

impl Drop for BindGuard {
    fn drop(&mut self) {
        if let Some(pnic) = &self.pnic
            && let Err(error) = pnic.unbind(&self.rule)
        {
            trace!("failed to unbind port {}: {:?}", self.port(), error);
        }
    }
}

struct Mutable {
    tcp_conns: HashMap<TcpConnKey, Arc<TcpConn>>,
    tcp_listeners: TcpListenerMap,
    udp_ports: UdpPortMap,
    last_alloced_port: u16,
}

struct RxBuffers {
    header: [u8; RX_HEADER_LEN],
    payload: [u8; RX_PAYLOAD_LEN],
}

pub struct TcpIp {
    nic: Nic,
    pnic: Option<Arc<Nic>>,
    port_min: u16,
    port_max: u16,
    mutable: Mutex<Mutable>,
    rx_buffers: Mutex<RxBuffers>,
}

impl TcpIp {
    pub fn new(nic: Nic, pnic: Option<Arc<Nic>>, port_min: u16, port_max: u16) -> Arc<Self> {
        Arc::new(Self {
            nic,
            pnic,
            port_min,
            port_max,
            mutable: Mutex::new(Mutable {
                tcp_conns: HashMap::new(),
                tcp_listeners: TcpListenerMap::new(),
                udp_ports: UdpPortMap::new(),
                last_alloced_port: port_min,
            }),
            rx_buffers: Mutex::new(RxBuffers {
                header: [0; RX_HEADER_LEN],
                payload: [0; RX_PAYLOAD_LEN],
            }),
        })
    }

    /// Creates a virtual NIC for a container system.
    pub fn create_parent_nic(&self, port_len: u16) -> Result<(Nic, u16, u16), ErrorCode> {
        let Some(pnic) = &self.pnic else {
            return Err(ErrorCode::NotAllowed);
        };

        let nic = create_nic(pnic)?;

        // Look for a free ephemeral port range.
        let mut port_start = CONTAINER_PORT_START;
        while port_start + port_len <= INIT_PORT_MIN {
            let port_max = port_start + port_len - 1;
            let rule = RouteRule::new(PROTO_ANY, port_start, port_max);
            match pnic.bind(&rule, &nic) {
                Ok(()) => return Ok((nic, port_start, port_max)),
                Err(ErrorCode::AlreadyExists) => port_start += port_len,
                Err(error) => return Err(error),
            }
        }

        Err(ErrorCode::OutOfBounds)
    }

    pub fn setup_container_nic(
        &self,
        nic: &Nic,
        host_addr: SocketAddrV4,
        child_ip: Ipv4Addr,
    ) -> Result<(), ErrorCode> {
        // Route: child -> ours.
        let peer_rule = RouteRule {
            protocols: PROTO_ANY,
            prefix_len: 32,
            port_min: host_addr.port(),
            port_max: host_addr.port(),
            ip: host_addr.ip().to_bits(),
            src_ip: child_ip.to_bits(),
        };
        nic.bind(&peer_rule, &self.nic)?;

        // Route: ours -> child.
        let our_rule = RouteRule {
            protocols: PROTO_ANY,
            prefix_len: 32,
            port_min: 1,
            port_max: u16::MAX,
            ip: child_ip.to_bits(),
            src_ip: host_addr.ip().to_bits(),
        };
        self.nic.bind(&our_rule, nic)?;

        Ok(())
    }

    pub fn subscribe(&self, poll: &Poll, cookie: usize) -> Result<(), ErrorCode> {
        self.nic.subscribe(poll, cookie)
    }

    fn owns_port(&self, port: u16) -> bool {
        self.port_min <= port && port <= self.port_max
    }

    fn bind_port(&self, protocols: u8, ip: Ipv4Addr, port: u16) -> Result<Arc<BindGuard>, Errno> {
        let rule = RouteRule::new(protocols, port, port);
        if ip.is_loopback() || self.owns_port(port) {
            return Ok(Arc::new(BindGuard {
                ip,
                pnic: None,
                rule,
            }));
        }

        let Some(pnic) = &self.pnic else {
            return Err(Errno::EACCES);
        };

        match pnic.bind(&rule, &self.nic) {
            Ok(()) => {}
            Err(ErrorCode::AlreadyExists) => return Err(Errno::EADDRINUSE),
            Err(error) => return Err(error.into()),
        }
        Ok(Arc::new(BindGuard {
            ip,
            pnic: Some(pnic.clone()),
            rule,
        }))
    }

    pub fn create_tcp_socket(self: &Arc<Self>) -> Result<Arc<TcpSocket>, ErrorCode> {
        TcpSocket::new(self.clone())
    }

    pub fn create_udp_socket(self: &Arc<Self>) -> Result<Arc<UdpSocket>, ErrorCode> {
        UdpSocket::new(self.clone())
    }

    pub fn send_tcp_segment(
        &self,
        remote: Endpoint,
        local_port: u16,
        segment: Segment,
    ) -> Result<(), ErrorCode> {
        let header = HeaderBuilder::new().build(remote, local_port, &segment);
        self.nic.send(&header, segment.payload)
    }

    pub fn send_rst(&self, pkt: &TcpPacketInfo) {
        let flags = TcpFlags::from_u8(pkt.flags);
        if flags.contains(TcpFlags::RST) {
            return;
        }

        let (seq, ack, rst_flags) = if flags.contains(TcpFlags::ACK) {
            (pkt.ack, 0, TcpFlags::RST)
        } else if flags.contains(TcpFlags::SYN) {
            // Acknowledge the SYN and send a RST.
            (0, pkt.seq.wrapping_add(1), TcpFlags::RST | TcpFlags::ACK)
        } else {
            trace!("dropped a TCP segment without ACK or SYN");
            return;
        };

        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };
        let segment = Segment {
            seq,
            ack,
            window_size: 0,
            flags: rst_flags,
            payload: &[],
        };
        if let Err(error) = self.send_tcp_segment(remote, pkt.local_port, segment) {
            trace!("failed to send RST: {:?}", error);
        }
    }

    pub fn add_tcp_listener(&self, port: u16, listener: Arc<TcpListener>) -> Result<(), ErrorCode> {
        self.mutable.lock().tcp_listeners.add(port, listener)
    }

    fn alloc_port(
        &self,
        last_alloced_port: &mut u16,
        protocols: u8,
        ip: Ipv4Addr,
        in_use: impl Fn(u16) -> bool,
    ) -> Result<Arc<BindGuard>, Errno> {
        let num_ports = self.port_max - self.port_min + 1;
        let start = *last_alloced_port - self.port_min + 1;
        for i in 0..num_ports {
            let port = self.port_min + (start + i) % num_ports;
            if !in_use(port) {
                *last_alloced_port = port;
                return self.bind_port(protocols, ip, port);
            }
        }

        Err(Errno::EADDRNOTAVAIL)
    }

    /// Binds a port, or allocates one if `port` is zero.
    fn bind(
        &self,
        last_alloced_port: &mut u16,
        protocols: u8,
        ip: Ipv4Addr,
        port: u16,
        in_use: impl Fn(u16) -> bool,
    ) -> Result<Arc<BindGuard>, Errno> {
        if port == 0 {
            return self.alloc_port(last_alloced_port, protocols, ip, in_use);
        }

        if in_use(port) {
            return Err(Errno::EADDRINUSE);
        }

        self.bind_port(protocols, ip, port)
    }

    pub fn bind_tcp(
        &self,
        ip: Ipv4Addr,
        port: u16,
        options: BindOptions,
    ) -> Result<Arc<BindGuard>, Errno> {
        let mutable = &mut *self.mutable.lock();
        let listeners = &mut mutable.tcp_listeners;
        if options.reuse_addr
            && let Some(bind_guard) = listeners.find_reusable(ip, port)
        {
            return Ok(bind_guard);
        }

        if options.reuse_port
            && let Some(bind_guard) = listeners.find_shared(ip, port)
        {
            return Ok(bind_guard);
        }

        let bind_guard = self.bind(
            &mut mutable.last_alloced_port,
            PROTO_IPV4 | PROTO_TCP,
            ip,
            port,
            |port| listeners.is_bound(port),
        )?;

        listeners.add_bound_port(&bind_guard, options.reuse_port);
        Ok(bind_guard)
    }

    pub fn bind_udp(
        &self,
        ip: Ipv4Addr,
        port: u16,
        reuse_port: bool,
        rx_queue: Arc<RxQueue>,
    ) -> Result<Arc<BindGuard>, Errno> {
        let mutable = &mut *self.mutable.lock();
        let udp_ports = &mut mutable.udp_ports;
        if reuse_port && let Some(bind_guard) = udp_ports.find_shared(ip, port) {
            udp_ports.add(&bind_guard, rx_queue)?;
            return Ok(bind_guard);
        }

        let bind_guard = self.bind(
            &mut mutable.last_alloced_port,
            PROTO_IPV4 | PROTO_UDP,
            ip,
            port,
            |port| udp_ports.is_bound(port),
        )?;

        udp_ports.add(&bind_guard, rx_queue)?;
        if reuse_port {
            udp_ports.share(&bind_guard);
        }

        Ok(bind_guard)
    }

    pub fn connect_udp(
        &self,
        port: u16,
        remote: Endpoint,
        rx_queue: Arc<RxQueue>,
    ) -> Result<(), Errno> {
        let mut mutable = self.mutable.lock();
        mutable.udp_ports.connect(port, remote, rx_queue)
    }

    pub fn unbind_udp(&self, port: u16, rx_queue: &RxQueue) {
        self.mutable.lock().udp_ports.remove(port, rx_queue);
    }

    pub fn send_udp(
        &self,
        remote: Endpoint,
        local_port: u16,
        payload: &[u8],
    ) -> Result<(), ErrorCode> {
        let builder = UdpHeaderBuilder::new();
        let header = builder.build(remote, local_port, payload.len());
        self.nic.send(&header, payload)
    }

    pub fn connect_tcp(
        self: &Arc<Self>,
        remote: Endpoint,
        bind_guard: Option<Arc<BindGuard>>,
        wait_queue: Arc<WaitQueue>,
    ) -> Result<Arc<TcpConn>, Errno> {
        if remote.ip == 0 || remote.port == 0 {
            return Err(Errno::EINVAL);
        }

        let mut iss = [0; 4];
        crate::random::read(&mut iss)?;

        let mut guard = self.mutable.lock();
        let mutable = &mut *guard;
        let bind_guard = match bind_guard {
            Some(bind_guard) => {
                let key = TcpConnKey::new(bind_guard.port(), remote);
                if mutable.tcp_conns.contains_key(&key) {
                    return Err(Errno::EADDRINUSE);
                }

                bind_guard
            }
            None => {
                self.alloc_port(
                    &mut mutable.last_alloced_port,
                    PROTO_IPV4 | PROTO_TCP,
                    Ipv4Addr::UNSPECIFIED,
                    |port| {
                        mutable
                            .tcp_conns
                            .contains_key(&TcpConnKey::new(port, remote))
                    },
                )?
            }
        };

        let local_port = bind_guard.port();
        let conn = TcpConn::new_active(
            self.clone(),
            wait_queue,
            remote,
            u32::from_ne_bytes(iss),
            bind_guard,
        )?;

        // Register the flow.
        mutable
            .tcp_conns
            .insert(TcpConnKey::new(local_port, remote), conn.clone());
        drop(guard);

        // Start handshake.
        conn.start_active();
        Ok(conn)
    }

    pub fn connect_tcp_to(self: &Arc<Self>, addr: SocketAddrV4) -> Result<Arc<TcpConn>, Errno> {
        let remote = Endpoint {
            ip: addr.ip().to_bits(),
            port: addr.port(),
        };
        let wait_queue = Arc::new(WaitQueue::new()?);
        self.connect_tcp(remote, None, wait_queue)
    }

    pub fn add_tcp_conn(&self, conn: Arc<TcpConn>, pkt: &TcpPacketInfo) -> Result<(), ErrorCode> {
        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };

        let mut mutable = self.mutable.lock();
        if mutable
            .tcp_conns
            .contains_key(&TcpConnKey::new(pkt.local_port, remote))
        {
            return Err(ErrorCode::AlreadyExists);
        }

        mutable
            .tcp_conns
            .insert(TcpConnKey::new(pkt.local_port, remote), conn);
        Ok(())
    }

    pub fn remove_tcp_conn(&self, local_port: u16, remote: Endpoint, conn: &TcpConn) {
        let mut mutable = self.mutable.lock();
        let key = TcpConnKey::new(local_port, remote);
        if let Some(registered) = mutable.tcp_conns.get(&key)
            && core::ptr::eq(Arc::as_ptr(registered), conn)
        {
            mutable.tcp_conns.remove(&key);
        }
    }

    pub fn unbind_tcp_listener(&self, port: u16, listener: &TcpListener) {
        self.mutable.lock().tcp_listeners.remove(port, listener);
    }

    pub fn handle_rx(&self) {
        let mut rx_buffers = self.rx_buffers.lock();
        let RxBuffers { header, payload } = &mut *rx_buffers;

        loop {
            let payload_len = match self.nic.recv(header, payload) {
                Ok(len) => len,
                Err(error) if error == ErrorCode::Empty => return,
                Err(error) if error == ErrorCode::OutOfBounds => {
                    trace!("dropped an oversized network packet");
                    continue;
                }
                Err(_) => panic!("failed to receive a network packet"),
            };

            let payload = &payload[..payload_len];
            match header[offset_of!(Ipv4Header, protocol)] {
                IP_PROTO_TCP => self.handle_tcp_rx(header, payload),
                IP_PROTO_UDP => self.handle_udp_rx(header, payload),
                _ => {}
            }
        }
    }

    fn handle_tcp_rx(&self, header: &[u8], payload: &[u8]) {
        let pkt = TcpPacketInfo::parse(header);

        // Lookup the flow or listener.
        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };

        let mutable = self.mutable.lock();

        // Search for an established connection.
        let conn = mutable
            .tcp_conns
            .get(&TcpConnKey::new(pkt.local_port, remote))
            .cloned();

        if let Some(conn) = conn {
            drop(mutable);
            conn.handle_rx(&pkt, payload);
            return;
        }

        // This packet is not for an established connection. Try routing it to
        // a listener.
        let listener = mutable.tcp_listeners.route(pkt.local_port, remote);
        drop(mutable);

        if let Some(listener) = listener
            && listener.accepts(pkt.local_ip)
        {
            listener.handle_rx(&pkt, payload);
            return;
        }

        // No sockets are interested in this packet. Send a RST.
        self.send_rst(&pkt);
    }

    fn handle_udp_rx(&self, header: &[u8], payload: &[u8]) {
        let pkt = UdpPacketInfo::parse(header);

        let Some(payload) = payload.get(..pkt.payload_len) else {
            return;
        };

        let mutable = self.mutable.lock();
        let rx_queue = mutable
            .udp_ports
            .route(pkt.local_ip, pkt.local_port, pkt.remote);
        drop(mutable);

        if let Some(rx_queue) = rx_queue {
            rx_queue.handle_rx(pkt.remote, payload);
        }
    }

    pub fn handle_timeouts(&self, now: MonoTime) -> Option<MonoTime> {
        let mutable = self.mutable.lock();
        if mutable.tcp_conns.is_empty() {
            return None;
        }

        let mut conns = Vec::new();
        for conn in mutable.tcp_conns.values() {
            conns.push(conn.clone());
        }
        drop(mutable);

        let mut earliest = None;
        for conn in conns {
            let Some(deadline) = conn.poll(now) else {
                continue;
            };

            match earliest {
                Some(earliest) if deadline.duration_since(earliest).is_some() => {}
                _ => earliest = Some(deadline),
            }
        }

        earliest
    }
}
