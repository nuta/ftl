use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::mutex::Mutex;
use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::trace;
use ftl_types::error::ErrorCode;
use ftl_types::time::Duration;

use super::buffer::TCP_BUFFER_SIZE;
use super::conn::TcpConn;
use super::packet::Endpoint;
use super::packet::Segment;
use super::packet::TcpFlags;
use super::packet::TcpPacketInfo;
use crate::net::tcpip::BindGuard;
use crate::net::tcpip::TcpIp;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::socket::SockAddr;
use crate::vfs::Context;
use crate::wait_queue::WaitQueue;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Handshake {
    remote: Endpoint,
    local_iss: u32,
    remote_rcv_nxt: u32,
    remote_rcv_wnd: u16,
    deadline: MonoTime,
}

struct Mutable {
    backlog: usize,
    inflights: Vec<Handshake>,
    established: VecDeque<Arc<TcpConn>>,
}

impl Mutable {
    fn find_handshake(&self, remote: Endpoint) -> Option<usize> {
        for index in 0..self.inflights.len() {
            if self.inflights[index].remote == remote {
                return Some(index);
            }
        }

        None
    }

    fn evict_expired_handshakes(&mut self, now: MonoTime) {
        let mut index = 0;
        while index < self.inflights.len() {
            if now.duration_since(self.inflights[index].deadline).is_some() {
                self.inflights.remove(index);
            } else {
                index += 1;
            }
        }
    }
}

pub struct TcpListener {
    tcpip: Arc<TcpIp>,
    wait_queue: Arc<WaitQueue>,
    bind_guard: Arc<BindGuard>,
    mutable: Mutex<Mutable>,
}

impl TcpListener {
    pub fn new(
        tcpip: Arc<TcpIp>,
        wait_queue: Arc<WaitQueue>,
        bind_guard: Arc<BindGuard>,
        backlog: usize,
    ) -> Result<Arc<Self>, Errno> {
        let local_port = bind_guard.port();
        let listener = Arc::new(Self {
            tcpip: tcpip.clone(),
            wait_queue,
            bind_guard,
            mutable: Mutex::new(Mutable {
                backlog,
                inflights: Vec::new(),
                established: VecDeque::new(),
            }),
        });

        match tcpip.add_tcp_listener(local_port, listener.clone()) {
            Ok(()) => Ok(listener),
            Err(ErrorCode::AlreadyExists) => Err(Errno::EADDRINUSE),
            Err(error) => Err(error.into()),
        }
    }

    fn notify(&self) {
        self.wait_queue.notify(Some(POLLIN));
    }

    pub fn shares_port_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bind_guard, &other.bind_guard)
    }

    pub fn has_handshake(&self, remote: Endpoint) -> bool {
        self.mutable.lock().find_handshake(remote).is_some()
    }

    pub fn accepts(&self, ip: u32) -> bool {
        self.bind_guard.accepts(ip)
    }

    pub fn local_addr(&self) -> SockAddr {
        self.bind_guard.local_addr()
    }

    pub fn set_backlog(&self, backlog: usize) {
        self.mutable.lock().backlog = backlog;
    }

    pub fn is_readable(&self) -> bool {
        !self.mutable.lock().established.is_empty()
    }

    /// `accept(2)` implementation (non-blocking).
    pub fn try_accept(&self) -> Option<Arc<TcpConn>> {
        self.mutable.lock().established.pop_front()
    }

    pub fn do_accept(&self, ctx: Context<'_>, nonblocking: bool) -> Result<Arc<TcpConn>, Errno> {
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            if let Some(conn) = self.try_accept() {
                return Ok(conn);
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    fn send_syn_ack(&self, handshake: &Handshake) {
        let segment = Segment {
            seq: handshake.local_iss,
            ack: handshake.remote_rcv_nxt,
            window_size: TCP_BUFFER_SIZE as u16,
            flags: TcpFlags::SYN | TcpFlags::ACK,
            payload: &[],
        };

        if let Err(err) =
            self.tcpip
                .send_tcp_segment(handshake.remote, self.bind_guard.port(), segment)
        {
            trace!("failed to send SYN-ACK packet: {:?}", err);
        }
    }

    fn reset_handshake(&self, pkt: &TcpPacketInfo) {
        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };

        // Find the handshake with this peer.
        let mut mutable = self.mutable.lock();
        let Some(index) = mutable.find_handshake(remote) else {
            return;
        };

        let handshake = mutable.inflights[index];
        if pkt.seq != handshake.remote_rcv_nxt {
            // Unexpected sequence number. Ignore this RST.
            return;
        }

        // Remove the handshake.
        mutable.inflights.remove(index);
    }

    fn start_handshake(&self, pkt: &TcpPacketInfo) {
        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };

        let mut iss = [0; 4];
        if let Err(err) = crate::random::read(&mut iss) {
            trace!("failed to generate ISS: {:?}, dropping SYN", err);
            return;
        }

        let mut mutable = self.mutable.lock();

        // Check if the handshake with the peer is already in progress.
        if let Some(index) = mutable.find_handshake(remote) {
            let handshake = mutable.inflights[index];
            drop(mutable);

            // Send a SYN-ACK packet again.
            self.send_syn_ack(&handshake);
            return;
        }

        // Do we have room for a new connection?
        let now = MonoTime::now();
        if mutable.inflights.len() + mutable.established.len() >= mutable.backlog {
            mutable.evict_expired_handshakes(now);
        }

        if mutable.inflights.len() + mutable.established.len() >= mutable.backlog {
            // No room for a new connection.
            return;
        }

        // Start a new handshake.
        // TODO: SYN cookie support
        let handshake = Handshake {
            remote,
            local_iss: u32::from_ne_bytes(iss),
            remote_rcv_nxt: pkt.seq.wrapping_add(1),
            remote_rcv_wnd: pkt.window_size,
            deadline: now + HANDSHAKE_TIMEOUT,
        };
        mutable.inflights.push(handshake);
        drop(mutable);
        self.send_syn_ack(&handshake);
    }

    // Receives an ACK, which is typically ACKing our SYN-ACK packet.
    fn finish_handshake(&self, pkt: &TcpPacketInfo, payload: &[u8]) {
        let remote = Endpoint {
            ip: pkt.remote_ip,
            port: pkt.remote_port,
        };

        // Find the handshake with this peer.
        let handshake = {
            let mut mutable = self.mutable.lock();
            let Some(index) = mutable.find_handshake(remote) else {
                // No handshake with this peer.
                drop(mutable);
                self.tcpip.send_rst(pkt);
                return;
            };

            let expected_ack = mutable.inflights[index].local_iss.wrapping_add(1);
            if pkt.ack != expected_ack {
                // Unexpected ACK.
                return;
            }

            if pkt.seq != mutable.inflights[index].remote_rcv_nxt {
                // Unexpected sequence number.
                return;
            }

            mutable.inflights.remove(index)
        };

        // The connection has been established.
        let conn = match TcpConn::new_established(
            self.tcpip.clone(),
            handshake.remote,
            handshake.local_iss,
            handshake.remote_rcv_nxt,
            handshake.remote_rcv_wnd,
            self.bind_guard.clone(),
        ) {
            Ok(conn) => conn,
            Err(error) => {
                trace!(
                    "failed to create connection: {:?}, dropping this connection",
                    error
                );
                return;
            }
        };

        if let Err(err) = self.tcpip.add_tcp_conn(conn.clone(), pkt) {
            trace!("failed to add connection: {:?}", err);
            return;
        }

        // Handle this packet in the new conn object.
        conn.handle_rx(pkt, payload);
        if conn.is_closed() {
            return;
        }

        // Add the connection to accept later.
        self.mutable.lock().established.push_back(conn);
        self.notify();
    }

    pub fn handle_rx(&self, pkt: &TcpPacketInfo, payload: &[u8]) {
        let flags = TcpFlags::from_u8(pkt.flags);
        if flags.contains(TcpFlags::RST) {
            self.reset_handshake(pkt);
            return;
        }

        if flags.contains(TcpFlags::SYN) {
            self.start_handshake(pkt);
            return;
        }

        if flags.contains(TcpFlags::ACK) {
            self.finish_handshake(pkt, payload);
        }
    }

    pub fn close(&self) {
        // Close all connections in the backlog.
        let established = core::mem::take(&mut self.mutable.lock().established);
        for conn in established {
            conn.do_close();
        }

        // Unbind the listening port.
        self.tcpip.unbind_tcp_listener(self.bind_guard.port(), self);
    }
}
