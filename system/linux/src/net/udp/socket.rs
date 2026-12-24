use alloc::sync::Arc;
use core::net::Ipv4Addr;

use ftl::mutex::Mutex;
use ftl::time::MonoTime;
use ftl::time::MonoTimeExt;
use ftl_types::error::ErrorCode;
use ftl_types::time::Duration;

use super::rx_queue::Datagram;
use super::rx_queue::RxQueue;
use crate::net::ipv4::Endpoint;
use crate::net::tcpip::BindGuard;
use crate::net::tcpip::TcpIp;
use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::socket::AF_INET;
use crate::types::sys::socket::IP_MTU_DISCOVER;
use crate::types::sys::socket::IP_RECVERR;
use crate::types::sys::socket::IP_TOS;
use crate::types::sys::socket::IP_TTL;
use crate::types::sys::socket::IPPROTO_IP;
use crate::types::sys::socket::IPPROTO_UDP;
use crate::types::sys::socket::SO_BROADCAST;
use crate::types::sys::socket::SO_DOMAIN;
use crate::types::sys::socket::SO_ERROR;
use crate::types::sys::socket::SO_PROTOCOL;
use crate::types::sys::socket::SO_RCVBUF;
use crate::types::sys::socket::SO_RCVTIMEO;
use crate::types::sys::socket::SO_REUSEADDR;
use crate::types::sys::socket::SO_REUSEPORT;
use crate::types::sys::socket::SO_SNDBUF;
use crate::types::sys::socket::SO_TYPE;
use crate::types::sys::socket::SOCK_DGRAM;
use crate::types::sys::socket::SOL_SOCKET;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::stat::S_IFSOCK;
use crate::types::sys::stat::Stat;
use crate::types::sys::time::TimeVal;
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

const MAX_PAYLOAD_LEN: usize = 1500 - 20 - 8;

struct Mutable {
    bind_guard: Option<Arc<BindGuard>>,
    recv_timeout: Option<Duration>,
    reuse_port: bool,
}

pub struct UdpSocket {
    tcpip: Arc<TcpIp>,
    wait_queue: Arc<WaitQueue>,
    rx_queue: Arc<RxQueue>,
    mutable: Mutex<Mutable>,
}

impl UdpSocket {
    pub fn new(tcpip: Arc<TcpIp>) -> Result<Arc<Self>, ErrorCode> {
        let wait_queue = Arc::new(WaitQueue::new()?);
        Ok(Arc::new(Self {
            tcpip,
            rx_queue: Arc::new(RxQueue::new(wait_queue.clone())),
            wait_queue,
            mutable: Mutex::new(Mutable {
                bind_guard: None,
                recv_timeout: None,
                reuse_port: false,
            }),
        }))
    }

    fn do_bind(&self, ip: Ipv4Addr, port: u16) -> Result<(), Errno> {
        let mut mutable = self.mutable.lock();
        if mutable.bind_guard.is_some() {
            return Err(Errno::EINVAL);
        }

        let bind_guard =
            self.tcpip
                .bind_udp(ip, port, mutable.reuse_port, self.rx_queue.clone())?;
        mutable.bind_guard = Some(bind_guard);
        Ok(())
    }

    /// Ensures the socket has a local port.
    ///
    /// UDP sockets don't have to call bind(2) before sending packets, and the
    /// kernel assigns an ephemeral port.
    fn ensure_bound(&self) -> Result<u16, Errno> {
        let mut mutable = self.mutable.lock();
        if let Some(bind_guard) = &mutable.bind_guard {
            return Ok(bind_guard.port());
        }

        let bind_guard = self.tcpip.bind_udp(
            Ipv4Addr::UNSPECIFIED,
            0,
            mutable.reuse_port,
            self.rx_queue.clone(),
        )?;
        let port = bind_guard.port();
        mutable.bind_guard = Some(bind_guard);
        Ok(port)
    }

    fn send(&self, buf: &mut UserBuf<'_>, dest: Option<SockAddr>) -> Result<usize, Errno> {
        let remote = match (dest, self.rx_queue.peer()) {
            // The peer address is explicitly provided.
            (Some(SockAddr::Inet { ip, port }), _) => Endpoint::new_remote(ip, port),
            (Some(SockAddr::Unix { .. }), _) => return Err(Errno::EAFNOSUPPORT),
            // The peer address is implicitly set by connect(2).
            (None, Some(peer)) => peer,
            // We don't where to send the packet.
            (None, None) => return Err(Errno::EDESTADDRREQ),
        };

        if remote.port == 0 {
            return Err(Errno::EINVAL);
        }

        let len = buf.remaining();
        if len > MAX_PAYLOAD_LEN {
            return Err(Errno::EMSGSIZE);
        }

        let local_port = self.ensure_bound()?;
        let payload = buf.read_to_vec()?;
        self.tcpip.send_udp(remote, local_port, &payload)?;
        Ok(len)
    }

    fn get_recv_deadline(&self, now: MonoTime) -> Option<MonoTime> {
        let mutable = self.mutable.lock();
        let Some(timeout) = mutable.recv_timeout else {
            return None;
        };

        Some(now + timeout)
    }

    fn recv(
        &self,
        ctx: Context<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<Datagram, Errno> {
        let deadline = self.get_recv_deadline(MonoTime::now());
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let datagram = if flags.peek() {
                self.rx_queue.peek()
            } else {
                self.rx_queue.pop()
            };

            if let Some(datagram) = datagram {
                return Ok(datagram);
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

            match deadline {
                Some(deadline) => {
                    if sleep_guard.wait_until(deadline)? {
                        // The deadline was reached.
                        return Err(Errno::EAGAIN);
                    }
                }
                None => sleep_guard.wait()?,
            }
        }
    }
}

impl FileLike for UdpSocket {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFSOCK | 0o777, 0))
    }

    fn bind(self: Arc<Self>, _ctx: Context<'_>, addr: SockAddr) -> Result<(), Errno> {
        match addr {
            SockAddr::Inet { ip, port } => self.do_bind(Ipv4Addr::from_bits(ip), port),
            SockAddr::Unix { .. } => Err(Errno::EAFNOSUPPORT),
        }
    }

    /// Sets the remote (peer) address for the socket.
    fn connect(&self, _ctx: Context<'_>, addr: SockAddr, _nonblocking: bool) -> Result<(), Errno> {
        match addr {
            SockAddr::Inet { ip, port } => {
                if port == 0 {
                    return Err(Errno::EINVAL);
                }

                // Assign a local port if not already bound.
                let local_port = self.ensure_bound()?;

                let remote = Endpoint::new_remote(ip, port);
                self.tcpip
                    .connect_udp(local_port, remote, self.rx_queue.clone())
            }
            SockAddr::Unix { .. } => Err(Errno::EAFNOSUPPORT),
        }
    }

    fn setsockopt(&self, level: c_int, optname: c_int, optval: UserSlice<u8>) -> Result<(), Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_REUSEADDR) => Ok(()),
            (SOL_SOCKET, SO_REUSEPORT) => {
                let value = optval.read_as::<c_int>()?;
                self.mutable.lock().reuse_port = value != 0;
                Ok(())
            }
            (SOL_SOCKET, SO_BROADCAST) => Ok(()),
            (SOL_SOCKET, SO_RCVBUF | SO_SNDBUF) => Ok(()),
            (SOL_SOCKET, SO_RCVTIMEO) => {
                let timeval = optval.read_as::<TimeVal>()?;
                let nanos = timeval.to_nanos().ok_or(Errno::EINVAL)?;

                let mut mutable = self.mutable.lock();
                mutable.recv_timeout = match nanos {
                    0 => None,
                    _ => Some(Duration::from_nanos(nanos)),
                };
                Ok(())
            }
            (IPPROTO_IP, IP_TOS | IP_TTL | IP_MTU_DISCOVER | IP_RECVERR) => Ok(()),
            _ => Err(Errno::ENOTSUP),
        }
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_ERROR) => Ok(0),
            (SOL_SOCKET, SO_DOMAIN) => Ok(AF_INET),
            (SOL_SOCKET, SO_TYPE) => Ok(SOCK_DGRAM),
            (SOL_SOCKET, SO_PROTOCOL) => Ok(IPPROTO_UDP),
            _ => Err(Errno::ENOPROTOOPT),
        }
    }

    fn poll(&self) -> Result<c_short, Errno> {
        let mut status = POLLOUT;
        if !self.rx_queue.is_empty() {
            status |= POLLIN;
        }

        Ok(status)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.wait_queue)
    }

    fn peer_addr(&self) -> Result<SockAddr, Errno> {
        let peer = self.rx_queue.peer().ok_or(Errno::ENOTCONN)?;
        Ok(SockAddr::Inet {
            ip: peer.ip,
            port: peer.port,
        })
    }

    fn local_addr(&self) -> Result<SockAddr, Errno> {
        match &self.mutable.lock().bind_guard {
            Some(bind_guard) => Ok(bind_guard.local_addr()),
            None => Ok(SockAddr::Inet { ip: 0, port: 0 }),
        }
    }

    fn close(&self) {
        if let Some(bind_guard) = self.mutable.lock().bind_guard.take() {
            self.tcpip.unbind_udp(bind_guard.port(), &self.rx_queue);
        }
    }

    fn recvmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<(RecvLen, SockAddr), Errno> {
        let datagram = self.recv(ctx, flags, nonblocking)?;
        let copied_len = buf.write(&datagram.payload)?;
        let len = RecvLen {
            copied_len,
            message_len: datagram.payload.len(),
        };
        let addr = SockAddr::Inet {
            ip: datagram.src.ip,
            port: datagram.src.port,
        };
        Ok((len, addr))
    }

    fn sendmsg(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        dest: Option<SockAddr>,
        _flags: c_int,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.send(buf, dest)
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let datagram = self.recv(ctx, RecvFlags::empty(), nonblocking)?;
        buf.write(&datagram.payload)
    }

    fn write(
        &self,
        _ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        _nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.send(buf, None)
    }
}
