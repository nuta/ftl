use alloc::sync::Arc;
use core::cmp::min;

use ftl::mutex::Mutex;
use ftl::mutex::MutexGuard;
use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl::trace;
use ftl_types::error::ErrorCode;
use ftl_types::time::Duration;

use super::buffer::TCP_BUFFER_SIZE;
use super::buffer::TcpBuffer;
use super::packet::Endpoint;
use super::packet::Segment;
use super::packet::TcpFlags;
use super::packet::TcpPacketInfo;
use crate::net::tcpip::BindGuard;
use crate::net::tcpip::TcpIp;
use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLERR;
use crate::types::sys::poll::POLLHUP;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::poll::POLLRDHUP;
use crate::types::sys::socket::AF_INET;
use crate::types::sys::socket::IP_MTU_DISCOVER;
use crate::types::sys::socket::IP_RECVERR;
use crate::types::sys::socket::IP_TOS;
use crate::types::sys::socket::IP_TTL;
use crate::types::sys::socket::IPPROTO_IP;
use crate::types::sys::socket::IPPROTO_TCP;
use crate::types::sys::socket::Linger;
use crate::types::sys::socket::SHUT_RD;
use crate::types::sys::socket::SHUT_RDWR;
use crate::types::sys::socket::SHUT_WR;
use crate::types::sys::socket::SO_DOMAIN;
use crate::types::sys::socket::SO_ERROR;
use crate::types::sys::socket::SO_KEEPALIVE;
use crate::types::sys::socket::SO_LINGER;
use crate::types::sys::socket::SO_PROTOCOL;
use crate::types::sys::socket::SO_RCVBUF;
use crate::types::sys::socket::SO_REUSEPORT;
use crate::types::sys::socket::SO_SNDBUF;
use crate::types::sys::socket::SO_TYPE;
use crate::types::sys::socket::SOCK_STREAM;
use crate::types::sys::socket::SOL_SOCKET;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::socket::TCP_CORK;
use crate::types::sys::socket::TCP_KEEPCNT;
use crate::types::sys::socket::TCP_KEEPIDLE;
use crate::types::sys::socket::TCP_KEEPINTVL;
use crate::types::sys::socket::TCP_NODELAY;
use crate::types::sys::socket::TCP_QUICKACK;
use crate::types::sys::socket::TCP_USER_TIMEOUT;
use crate::types::sys::stat::S_IFSOCK;
use crate::types::sys::stat::Stat;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::user::UserSlice;
use crate::vfs::ANON_FS;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::RecvFlags;
use crate::vfs::RecvLen;
use crate::vfs::addr_as_ino;
use crate::wait_queue::WaitQueue;

// TODO: Should we make this configurable?
const MAX_SEGMENT_DATA_LEN: usize = 1460;
const CLOSING_TIMEOUT: Duration = Duration::from_secs(5);
const SYN_TIMEOUT_SECS: u64 = 1;
const MAX_SYN_RETRIES: u32 = 5;
const RTO_SECS: u64 = 1;
const MAX_RTO_RETRIES: u32 = 8;
const MAX_ZWP_BACKOFF: u32 = 6;
const DELAYED_ACK_TIMEOUT: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    SynSent,
    Established,
    CloseWait,
    LastAck,
    FinWait1,
    FinWait2,
    Closing,
    Closed,
}

struct Mutable {
    state: State,
    write_closed: bool,
    read_closed: bool,
    /// The file descriptor has been closed.
    fd_closed: bool,
    snd_una: u32,
    snd_nxt: u32,
    snd_wnd: u16,
    rcv_nxt: u32,
    tx_buffer: TcpBuffer,
    rx_buffer: TcpBuffer,
    peer_closed: bool,
    linger: Option<Duration>,
    closing_deadline: Option<MonoTime>,
    syn_deadline: Option<MonoTime>,
    syn_retries: u32,
    rto_deadline: Option<MonoTime>,
    rto_retries: u32,
    zwp_deadline: Option<MonoTime>,
    zwps: u32,
    ack_deadline: Option<MonoTime>,
    error: Option<Errno>,
}

pub struct TcpConn {
    tcpip: Arc<TcpIp>,
    wait_queue: Arc<WaitQueue>,
    remote: Endpoint,
    bind_guard: Arc<BindGuard>,
    mutable: Mutex<Mutable>,
}

impl TcpConn {
    pub fn new_established(
        tcpip: Arc<TcpIp>,
        remote: Endpoint,
        local_iss: u32,
        remote_rcv_nxt: u32,
        remote_rcv_wnd: u16,
        bind_guard: Arc<BindGuard>,
    ) -> Result<Arc<Self>, ErrorCode> {
        let wq = WaitQueue::new();
        let conn = Self::new_active(tcpip, Arc::new(wq), remote, local_iss, bind_guard)?;
        let mut mutable = conn.mutable.lock();
        mutable.state = State::Established;
        mutable.snd_una = mutable.snd_nxt;
        mutable.snd_wnd = remote_rcv_wnd;
        mutable.rcv_nxt = remote_rcv_nxt;
        drop(mutable);
        Ok(conn)
    }

    pub fn new_active(
        tcpip: Arc<TcpIp>,
        wait_queue: Arc<WaitQueue>,
        remote: Endpoint,
        local_iss: u32,
        bind_guard: Arc<BindGuard>,
    ) -> Result<Arc<Self>, ErrorCode> {
        let mutable = Mutable {
            state: State::SynSent,
            write_closed: false,
            read_closed: false,
            fd_closed: false,
            snd_una: local_iss,
            snd_nxt: local_iss.wrapping_add(1),
            snd_wnd: 0,
            rcv_nxt: 0,
            tx_buffer: TcpBuffer::new()?,
            rx_buffer: TcpBuffer::new()?,
            peer_closed: false,
            linger: None,
            closing_deadline: None,
            syn_deadline: None,
            syn_retries: 0,
            rto_deadline: None,
            rto_retries: 0,
            zwp_deadline: None,
            zwps: 0,
            ack_deadline: None,
            error: None,
        };

        Ok(Arc::new(Self {
            tcpip,
            wait_queue,
            remote,
            bind_guard,
            mutable: Mutex::new(mutable),
        }))
    }

    fn notify(&self) {
        self.wait_queue.notify(None);
    }

    pub fn is_closed(&self) -> bool {
        self.mutable.lock().state == State::Closed
    }

    pub fn local_addr(&self) -> SockAddr {
        self.bind_guard.local_addr()
    }

    pub fn take_error(&self) -> Option<Errno> {
        self.mutable.lock().error.take()
    }

    pub fn is_connecting(&self) -> bool {
        self.mutable.lock().state == State::SynSent
    }

    fn remove_if_closed(&self) {
        if self.is_closed() {
            self.tcpip
                .remove_tcp_conn(self.bind_guard.port(), self.remote, self);
        }
    }

    pub fn poll(&self, now: MonoTime) -> Option<MonoTime> {
        self.do_poll(now);
        self.remove_if_closed();
        self.mutable.lock().ack_deadline
    }

    fn do_poll(&self, now: MonoTime) {
        let mut mutable = self.mutable.lock();

        // Active open connections.
        if mutable.state == State::SynSent {
            let expired = match mutable.syn_deadline {
                Some(deadline) => deadline.is_elapsed(now),
                None => false,
            };

            if !expired {
                // Too early to retransmit a SYN.
                return;
            }

            if mutable.syn_retries >= MAX_SYN_RETRIES {
                self.destroy(mutable, Errno::ETIMEDOUT);
                return;
            }

            // Retransmit a SYN.
            mutable.syn_retries += 1;
            if let Err(err) = self.send_syn(&mut mutable) {
                trace!("failed to retransmit SYN: {:?}", err);
            }

            return;
        }

        // Check retransmission timeout.
        if mutable.state != State::Closed
            && let Some(deadline) = mutable.rto_deadline
            && deadline.is_elapsed(now)
        {
            if mutable.rto_retries >= MAX_RTO_RETRIES {
                // Too many retransmissions. Give up and destroy the
                // connection.
                self.destroy(mutable, Errno::ETIMEDOUT);
                return;
            }

            // Retransmit the segment.
            mutable.rto_retries += 1;
            self.retransmit(&mut mutable);
        }

        // Check zero window probe timeout.
        if mutable.state != State::Closed
            && let Some(deadline) = mutable.zwp_deadline
            && deadline.is_elapsed(now)
        {
            self.send_zwp(&mut mutable);
        }

        if let Some(deadline) = mutable.ack_deadline
            && deadline.is_elapsed(now)
        {
            self.send_ack(&mut mutable);
        }

        let Some(deadline) = mutable.closing_deadline else {
            return;
        };

        if !deadline.is_elapsed(now) {
            return;
        }

        // The deadline has passed. Mark the connection as closed.
        mutable.state = State::Closed;
        mutable.peer_closed = true;
        drop(mutable);
        self.notify();
    }

    /// Send a segment.
    fn send(&self, segment: Segment) -> Result<(), Errno> {
        self.tcpip
            .send_tcp_segment(self.remote, self.bind_guard.port(), segment)
            .map_err(Errno::from)
    }

    /// Aborts a connection with an error.
    fn destroy(&self, mut mutable: MutexGuard<'_, Mutable>, error: Errno) {
        mutable.state = State::Closed;
        mutable.peer_closed = true;
        mutable.error = Some(error);
        drop(mutable);
        self.notify();
    }

    /// Starts an active-open connection.
    ///
    /// This method does not return an error. It will retry sending the SYN
    /// later if it fails.
    pub fn start_active(&self) {
        let mut mutable = self.mutable.lock();
        if let Err(err) = self.send_syn(&mut mutable) {
            trace!("failed to send SYN: {:?}", err);
        }
    }

    /// Send a SYN packet, and arm a timeout for retransmission.
    fn send_syn(&self, mutable: &mut Mutable) -> Result<(), Errno> {
        let timeout = Duration::from_secs(SYN_TIMEOUT_SECS << mutable.syn_retries);
        mutable.syn_deadline = Some(MonoTime::now() + timeout);
        self.send(Segment {
            seq: mutable.snd_una,
            ack: 0,
            window_size: TCP_BUFFER_SIZE as u16,
            flags: TcpFlags::SYN,
            payload: &[],
        })
    }

    fn receive_syn_sent(&self, mut mutable: MutexGuard<'_, Mutable>, pkt: &TcpPacketInfo) {
        let flags = TcpFlags::from_u8(pkt.flags);
        if !flags.contains(TcpFlags::ACK) {
            // A reply to our SYN must set ACK.
            return;
        }

        if pkt.ack != mutable.snd_nxt {
            // The peer did not acknowledge our SYN. Send a RST if they didn't.
            self.tcpip.send_rst(pkt);
            return;
        }

        if flags.contains(TcpFlags::RST) {
            self.destroy(mutable, Errno::ECONNREFUSED);
            return;
        }

        if !flags.contains(TcpFlags::SYN) {
            return;
        }

        mutable.state = State::Established;
        mutable.snd_una = pkt.ack;
        mutable.snd_wnd = pkt.window_size;
        mutable.rcv_nxt = pkt.seq.wrapping_add(1);
        self.send_ack(&mut mutable);

        self.flush(&mut mutable);
        drop(mutable);
        self.notify();
    }

    /// Blocks until the connection completes (or fails) the handshake.
    pub fn wait_for_handshake(&self, ctx: Context<'_>, nonblocking: bool) -> Result<(), Errno> {
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mut mutable = self.mutable.lock();
            if let Some(error) = mutable.error.take() {
                return Err(error);
            }

            if mutable.state != State::SynSent {
                return Ok(());
            }

            if nonblocking {
                return Err(Errno::EINPROGRESS);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(mutable);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    /// Sends an ACK.
    fn send_ack(&self, mutable: &mut Mutable) {
        mutable.ack_deadline = None;
        let window_size = mutable.rx_buffer.writable_len() as u16;
        let segment = Segment {
            seq: mutable.snd_nxt,
            ack: mutable.rcv_nxt,
            window_size,
            flags: TcpFlags::ACK,
            payload: &[],
        };

        if let Err(error) = self.send(segment) {
            trace!("failed to send ACK: {:?}", error);
        }
    }

    /// Sends a FIN.
    fn send_fin(&self, mutable: &mut Mutable) {
        mutable.ack_deadline = None;
        let window_size = mutable.rx_buffer.writable_len() as u16;
        let segment = Segment {
            seq: mutable.snd_nxt,
            ack: mutable.rcv_nxt,
            window_size,
            flags: TcpFlags::FIN | TcpFlags::ACK,
            payload: &[],
        };

        if let Err(error) = self.send(segment) {
            // Log but continue anyway. We'll resend a FIN later after the
            // retransmission timer expires.
            trace!("failed to send FIN: {:?}", error);
        }

        // Arm a retransmission timer if it's not set.
        if mutable.rto_deadline.is_none() {
            self.reset_rto(mutable);
        }

        // Update our state.
        mutable.snd_nxt = mutable.snd_nxt.wrapping_add(1);
        mutable.state = match mutable.state {
            State::Established => State::FinWait1,
            State::CloseWait => State::LastAck,
            state => state,
        };
    }

    fn send_data(&self, mutable: &mut Mutable) {
        let inflight_len = mutable.snd_nxt.wrapping_sub(mutable.snd_una) as usize;

        // Check if it is in a "zero window" state.
        if mutable.snd_wnd == 0 && inflight_len == 0 && !mutable.tx_buffer.is_empty() {
            // The peer doesn't have room for more data. Send a zero window
            // probe to ask if it has some space now.
            if mutable.zwp_deadline.is_none() {
                self.reset_zwp_timer(mutable);
            }

            return;
        }

        mutable.zwp_deadline = None;
        mutable.zwps = 0;

        // Send segments as many as possible. Break the loop until it reaches
        // the peer's window size, or send all pending TX data.
        loop {
            let inflight_len = mutable.snd_nxt.wrapping_sub(mutable.snd_una) as usize;
            let window_len = mutable.snd_wnd as usize;
            let sendable_len = window_len.saturating_sub(inflight_len);
            let sendable_len = min(sendable_len, MAX_SEGMENT_DATA_LEN);
            let Some(payload) = mutable.tx_buffer.peek(inflight_len, sendable_len) else {
                break;
            };

            let window_size = mutable.rx_buffer.writable_len() as u16;
            let payload_len = payload.len();
            let segment = Segment {
                seq: mutable.snd_nxt,
                ack: mutable.rcv_nxt,
                window_size,
                flags: TcpFlags::ACK | TcpFlags::PSH,
                payload,
            };

            if let Err(e) = self.send(segment) {
                // Log but continue anyway. We'll resend the data later after the
                // retransmission timer expires.
                trace!("failed to send data: {:?}", e);
            }

            mutable.snd_nxt = mutable.snd_nxt.wrapping_add(payload_len as u32);
            mutable.ack_deadline = None;

            // Arm a retransmission timer if it's not set.
            if mutable.rto_deadline.is_none() {
                self.reset_rto(mutable);
            }
        }
    }

    /// Retransmits a segment (data or FIN).
    fn retransmit(&self, mutable: &mut Mutable) {
        self.reset_rto(mutable);

        let inflight_len = mutable.snd_nxt.wrapping_sub(mutable.snd_una) as usize;
        let len = min(inflight_len, MAX_SEGMENT_DATA_LEN);
        let (flags, payload) = match mutable.tx_buffer.peek(0, len) {
            // Retransmit data.
            Some(payload) => (TcpFlags::ACK | TcpFlags::PSH, payload),
            // Retransmit a FIN.
            None => (TcpFlags::FIN | TcpFlags::ACK, &[][..]),
        };

        let segment = Segment {
            seq: mutable.snd_una,
            ack: mutable.rcv_nxt,
            window_size: mutable.rx_buffer.writable_len() as u16,
            flags,
            payload,
        };

        if let Err(error) = self.send(segment) {
            trace!("failed to retransmit: {:?}", error);
        }
    }

    /// Sends "zero window probe", an empty ACK packet to ask the peer for
    /// its latest window size.
    ///
    /// https://datatracker.ietf.org/doc/html/rfc9293#name-zero-window-probing
    fn send_zwp(&self, mutable: &mut Mutable) {
        mutable.zwps = min(mutable.zwps + 1, MAX_ZWP_BACKOFF);
        self.reset_zwp_timer(mutable);

        let segment = Segment {
            seq: mutable.snd_nxt.wrapping_sub(1),
            ack: mutable.rcv_nxt,
            window_size: mutable.rx_buffer.writable_len() as u16,
            flags: TcpFlags::ACK,
            payload: &[],
        };

        if let Err(error) = self.send(segment) {
            trace!("failed to send zero window probe: {:?}", error);
        }
    }

    /// Resets the zero window probe timer.
    fn reset_zwp_timer(&self, mutable: &mut Mutable) {
        let timeout = Duration::from_secs(RTO_SECS << mutable.zwps);
        mutable.zwp_deadline = Some(MonoTime::now() + timeout);
    }

    /// Resets the retransmission timer.
    fn reset_rto(&self, mutable: &mut Mutable) {
        let timeout = Duration::from_secs(RTO_SECS << mutable.rto_retries);
        mutable.rto_deadline = Some(MonoTime::now() + timeout);
    }

    fn flush(&self, mutable: &mut Mutable) {
        if mutable.state != State::Established && mutable.state != State::CloseWait {
            // Notthing to send.
            return;
        }

        if mutable.write_closed && mutable.tx_buffer.is_empty() {
            // We've sent all data, and the peer has acknowledged it. It's time
            // to send a FIN.
            self.send_fin(mutable);
            return;
        }

        self.send_data(mutable);
    }

    /// Handles an ACK.
    fn handle_ack(&self, mutable: &mut Mutable, ack: u32) -> Option<usize> {
        let acked_len = ack.wrapping_sub(mutable.snd_una) as usize;
        let inflight_len = mutable.snd_nxt.wrapping_sub(mutable.snd_una) as usize;
        if acked_len > inflight_len {
            // Delayed ACK, where ack < snd_una, causes suspiciously very large
            // acked lengths. Ignore the acknowledgement, but continue processing
            // the segment since it may contain new data or FIN.
            if acked_len >= 1 << 31 {
                return Some(0);
            }

            return None;
        }

        if acked_len > 0 {
            mutable.snd_una = ack;
            mutable.tx_buffer.consume(acked_len);

            // The peer has acknowledged. This means the peer is still around,
            // so reset the retransmission timer.
            mutable.rto_retries = 0;
            self.reset_rto(mutable);
        }

        if mutable.snd_una != mutable.snd_nxt {
            // The peer has acknowledged part of the inflight data.
            return Some(acked_len);
        }

        // No more inflight data. No data to retransmit.
        mutable.rto_deadline = None;

        mutable.state = match mutable.state {
            State::FinWait1 => {
                // The application closed the socket file. Wait for the peer to
                // send a FIN, up to CLOSING_TIMEOUT.
                if mutable.fd_closed {
                    mutable.closing_deadline = Some(MonoTime::now() + CLOSING_TIMEOUT);
                }

                State::FinWait2
            }
            State::Closing | State::LastAck => State::Closed,
            state => state,
        };

        Some(acked_len)
    }

    /// Handles a FIN.
    fn handle_fin(&self, mutable: &mut Mutable, pkt: &TcpPacketInfo) {
        let fin_seq = pkt.seq.wrapping_add(pkt.payload_len as u32);
        if fin_seq != mutable.rcv_nxt {
            return;
        }

        mutable.rcv_nxt = mutable.rcv_nxt.wrapping_add(1);
        mutable.peer_closed = true;
        mutable.state = match mutable.state {
            State::Established => State::CloseWait,
            State::FinWait1 => {
                mutable.closing_deadline = Some(MonoTime::now() + CLOSING_TIMEOUT);
                State::Closing
            }
            State::FinWait2 => State::Closed,
            state => state,
        };
    }

    pub fn handle_rx(&self, pkt: &TcpPacketInfo, payload: &[u8]) {
        self.do_handle_rx(pkt, payload);
        self.remove_if_closed();
    }

    fn do_handle_rx(&self, pkt: &TcpPacketInfo, payload: &[u8]) {
        let flags = TcpFlags::from_u8(pkt.flags);
        let mut mutable = self.mutable.lock();
        if mutable.state == State::SynSent {
            self.receive_syn_sent(mutable, pkt);
            return;
        }

        // Handle out-of-order segments.
        if pkt.seq != mutable.rcv_nxt {
            // Send an ACK to tell the peer to resend the segment we want.
            self.send_ack(&mut mutable);
            return;
        }

        mutable.snd_wnd = pkt.window_size;

        // Handle RST.
        if flags.contains(TcpFlags::RST) {
            if !mutable.peer_closed {
                self.destroy(mutable, Errno::ECONNRESET);
                return;
            }

            mutable.state = State::Closed;
            drop(mutable);
            self.notify();
            return;
        }

        // Handle ACK.
        let acked_len = if flags.contains(TcpFlags::ACK) {
            match self.handle_ack(&mut mutable, pkt.ack) {
                Some(len) => len,
                None => return,
            }
        } else {
            0
        };

        let received_len = payload.len();
        let written_len = if mutable.read_closed {
            // Process won't read any more data. Discard the payload, but
            // acknowledge it.
            received_len
        } else if mutable.rx_buffer.writable_len() >= received_len {
            // Receive the TCP payload into the RX buffer.
            mutable.rx_buffer.write(payload)
        } else {
            0
        };

        if written_len > 0 {
            // Update the sequence number, and send an ACK to the peer.
            mutable.rcv_nxt = mutable.rcv_nxt.wrapping_add(written_len as u32);
        }

        // Handle FIN.
        let received_fin = flags.contains(TcpFlags::FIN);
        if flags.contains(TcpFlags::FIN) {
            self.handle_fin(&mut mutable, pkt);
        }

        let prev_snd_nxt = mutable.snd_nxt;
        self.flush(&mut mutable);
        if mutable.snd_nxt == prev_snd_nxt && (received_len > 0 || received_fin) {
            // Flush did not send any data.
            if received_fin || mutable.ack_deadline.is_some() {
                // Send an ACK to the peer now if we've received a FIN, or
                // received a second segment while delaying an ACK (see SHLD-19
                // in RFC9293).
                self.send_ack(&mut mutable);
            } else {
                // Otherwise, delay it to piggyback it on a response.
                mutable.ack_deadline = Some(MonoTime::now() + DELAYED_ACK_TIMEOUT);
            }
        }
        drop(mutable);

        if acked_len > 0 || received_len > 0 || received_fin {
            self.notify();
        }
    }

    /// Initiates a connection close.
    pub fn do_close(&self) {
        let mut mutable = self.mutable.lock();
        mutable.write_closed = true;
        mutable.fd_closed = true;

        // Don't wait for the peer's FIN forever.
        if mutable.state == State::FinWait2 {
            mutable.closing_deadline = Some(MonoTime::now() + CLOSING_TIMEOUT);
        }

        if mutable.state == State::SynSent {
            // The connection is not established yet, and it is safe to close
            // this socket immediately.
            mutable.state = State::Closed;
        }

        self.flush(&mut mutable);
    }

    pub fn do_shutdown(&self, how: c_int) -> Result<(), Errno> {
        // Determine what to do.
        let (shutdown_read, shutdown_write) = match how {
            SHUT_RD => (true, false),
            SHUT_WR => (false, true),
            SHUT_RDWR => (true, true),
            _ => {
                return Err(Errno::EINVAL);
            }
        };

        let mut mutable = self.mutable.lock();
        if mutable.state == State::Closed {
            return Err(Errno::ENOTCONN);
        }

        // The process won't read any more data.
        if shutdown_read {
            mutable.read_closed = true;
            mutable.rx_buffer.clear();
        }

        // The process won't write any more data.
        if shutdown_write {
            mutable.write_closed = true;
            self.flush(&mut mutable);
        }

        drop(mutable);
        self.notify();
        Ok(())
    }

    fn recv(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        if buf.is_empty() {
            return Ok(0);
        }

        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mut mutable = self.mutable.lock();
            if !mutable.rx_buffer.is_empty() {
                if flags.peek() {
                    return mutable.rx_buffer.peek_into(buf);
                }

                let was_window_small = mutable.rx_buffer.writable_len() < TCP_BUFFER_SIZE / 2;
                let len = mutable.rx_buffer.read_into(buf)?;

                // We've consumed some data. Tell the peer the new window size
                // if it was small (avoid sending ACKs for every single read).
                if was_window_small {
                    self.send_ack(&mut mutable);
                }

                return Ok(len);
            }

            if let Some(error) = mutable.error.take() {
                return Err(error);
            }

            if mutable.read_closed {
                return Ok(0);
            }

            if mutable.peer_closed || mutable.state == State::Closed {
                // RX buffer is empty, and the connection is closed.
                return Ok(0);
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(mutable);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    pub const ATOMIC_WRITE_MAX: usize = TCP_BUFFER_SIZE;

    /// Writes `header || buf[..len]` bytes atomically.
    ///
    /// This method blocks while the TX buffer is full.
    pub fn write_atomic(
        &self,
        ctx: Context<'_>,
        header: &[u8],
        buf: &mut UserBuf<'_>,
        len: usize,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        if len > buf.remaining() {
            return Err(Errno::EINVAL);
        }

        let total_len = header.len() + len;
        if total_len > Self::ATOMIC_WRITE_MAX {
            return Err(Errno::EMSGSIZE);
        }

        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mut mutable = self.mutable.lock();
            if let Some(error) = mutable.error.take() {
                return Err(error);
            }

            if mutable.write_closed {
                return Err(Errno::EPIPE);
            }

            if mutable.state != State::SynSent {
                if mutable.state != State::Established && mutable.state != State::CloseWait {
                    return Err(Errno::EPIPE);
                }

                if mutable.tx_buffer.writable_len() >= total_len {
                    // The connection is still writable and has enough space
                    // to write the entire frame. Write into the TX buffer.
                    let old_len = mutable.tx_buffer.readable_len();
                    mutable.tx_buffer.write(header);
                    if let Err(error) = mutable.tx_buffer.write_from(buf, len) {
                        mutable.tx_buffer.truncate(old_len);
                        return Err(error);
                    }

                    self.flush(&mut mutable);
                    return Ok(());
                }
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(mutable);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }
}

impl FileLike for TcpConn {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFSOCK | 0o777, 0))
    }

    fn recvmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<(RecvLen, SockAddr), Errno> {
        let n = self.recv(ctx, buf, flags, nonblocking)?;
        let len = RecvLen {
            copied_len: n,
            message_len: n,
        };
        let addr = self.peer_addr()?;
        Ok((len, addr))
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.recv(ctx, buf, RecvFlags::empty(), nonblocking)
    }

    fn sendmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _dest: Option<SockAddr>,
        _flags: c_int,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        // TODO: Handle dest and flags
        let mut pos = 0;
        self.write(ctx, buf, &mut pos, false, nonblocking)
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        if buf.is_empty() {
            return Ok(0);
        }

        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mut mutable = self.mutable.lock();
            if let Some(error) = mutable.error.take() {
                return Err(error);
            }

            if mutable.write_closed {
                return Err(Errno::EPIPE);
            }

            if mutable.state != State::SynSent {
                if mutable.state != State::Established && mutable.state != State::CloseWait {
                    // The connection is not in a writable state.
                    return Err(Errno::EPIPE);
                }

                let len = buf.remaining();
                let written_len = mutable.tx_buffer.write_from(buf, len)?;
                if written_len > 0 {
                    self.flush(&mut mutable);
                    return Ok(written_len);
                }
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(mutable);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    fn peer_addr(&self) -> Result<SockAddr, Errno> {
        Ok(SockAddr::Inet {
            ip: self.remote.ip,
            port: self.remote.port,
        })
    }

    fn local_addr(&self) -> Result<SockAddr, Errno> {
        Ok(TcpConn::local_addr(self))
    }

    fn setsockopt(&self, level: c_int, optname: c_int, optval: UserSlice<u8>) -> Result<(), Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_KEEPALIVE) => Ok(()),
            (SOL_SOCKET, SO_REUSEPORT) => Ok(()),
            (SOL_SOCKET, SO_RCVBUF | SO_SNDBUF) => Ok(()),
            (SOL_SOCKET, SO_LINGER) => {
                let linger = optval.read_as::<Linger>()?;
                let mut mutable = self.mutable.lock();

                if linger.l_onoff == 0 {
                    mutable.linger = None;
                    return Ok(());
                }

                if linger.l_linger <= 0 {
                    return Err(Errno::ENOTSUP);
                }

                mutable.linger = Some(Duration::from_secs(linger.l_linger as u64));
                Ok(())
            }
            (IPPROTO_TCP, TCP_NODELAY | TCP_CORK) => Ok(()),
            (IPPROTO_TCP, TCP_KEEPIDLE | TCP_KEEPINTVL | TCP_KEEPCNT) => Ok(()),
            (IPPROTO_TCP, TCP_QUICKACK | TCP_USER_TIMEOUT) => Ok(()),
            (IPPROTO_IP, IP_TOS | IP_TTL | IP_MTU_DISCOVER | IP_RECVERR) => Ok(()),
            _ => Err(Errno::ENOTSUP),
        }
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_ERROR) => {
                match self.take_error() {
                    Some(error) => Ok(error.as_int()),
                    None => Ok(0),
                }
            }
            (SOL_SOCKET, SO_DOMAIN) => Ok(AF_INET),
            (SOL_SOCKET, SO_TYPE) => Ok(SOCK_STREAM),
            (SOL_SOCKET, SO_PROTOCOL) => Ok(IPPROTO_TCP),
            (SOL_SOCKET, SO_RCVBUF | SO_SNDBUF) => Ok(TCP_BUFFER_SIZE as c_int),
            (IPPROTO_TCP, TCP_NODELAY) => Ok(1),
            _ => Err(Errno::ENOPROTOOPT),
        }
    }

    fn linger(&self, ctx: Context<'_>) -> Result<(), Errno> {
        let Some(timeout) = self.mutable.lock().linger else {
            return Ok(());
        };

        self.do_close();

        let deadline = MonoTime::now() + timeout;
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mutable = self.mutable.lock();

            // Is the connection closed?
            if matches!(mutable.state, State::FinWait2 | State::Closed) {
                return Ok(());
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(mutable);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            if sleep_guard.wait_until(deadline)? {
                return Ok(());
            }
        }
    }

    fn close(&self) {
        self.do_close();
    }

    fn shutdown(&self, how: c_int) -> Result<(), Errno> {
        self.do_shutdown(how)
    }

    fn readable_len(&self) -> Result<usize, Errno> {
        Ok(self.mutable.lock().rx_buffer.readable_len())
    }

    fn poll(&self) -> Result<c_short, Errno> {
        let mut status = 0;
        let mutable = self.mutable.lock();

        // This is readable if read() would return 0 anyway (EOF/closed).
        if !mutable.rx_buffer.is_empty()
            || mutable.peer_closed
            || mutable.read_closed
            || mutable.state == State::Closed
        {
            status |= POLLIN;
        }

        if !mutable.write_closed
            && (mutable.state == State::Established || mutable.state == State::CloseWait)
            && mutable.tx_buffer.writable_len() > 0
        {
            // The TX buffer has room for more data.
            status |= POLLOUT;
        }

        if mutable.write_closed {
            // Write won't block since it would fail with EPIPE immediately.
            status |= POLLOUT;
        }

        if mutable.peer_closed || mutable.read_closed {
            // No more data will arrive.
            status |= POLLRDHUP;
        }

        if mutable.write_closed && (mutable.peer_closed || mutable.read_closed) {
            // Both directions are shut down.
            status |= POLLHUP;
        }

        if mutable.state == State::Closed {
            status |= POLLOUT | POLLHUP;
        }

        if mutable.error.is_some() {
            status |= POLLERR | POLLOUT;
        }

        Ok(status)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.wait_queue)
    }
}
