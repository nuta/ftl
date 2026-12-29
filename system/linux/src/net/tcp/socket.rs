use alloc::sync::Arc;
use core::net::Ipv4Addr;

use ftl::mutex::Mutex;
use ftl_types::error::ErrorCode;

use super::buffer::TCP_BUFFER_SIZE;
use super::conn::TcpConn;
use super::listener::TcpListener;
use super::packet::Endpoint;
use crate::net::tcpip::BindGuard;
use crate::net::tcpip::BindOptions;
use crate::net::tcpip::TcpIp;
use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::socket::AF_INET;
use crate::types::sys::socket::IP_MTU_DISCOVER;
use crate::types::sys::socket::IP_RECVERR;
use crate::types::sys::socket::IP_TOS;
use crate::types::sys::socket::IP_TTL;
use crate::types::sys::socket::IPPROTO_IP;
use crate::types::sys::socket::IPPROTO_TCP;
use crate::types::sys::socket::SO_DOMAIN;
use crate::types::sys::socket::SO_ERROR;
use crate::types::sys::socket::SO_KEEPALIVE;
use crate::types::sys::socket::SO_LINGER;
use crate::types::sys::socket::SO_PROTOCOL;
use crate::types::sys::socket::SO_RCVBUF;
use crate::types::sys::socket::SO_REUSEADDR;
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

enum State {
    Init {
        bind_guard: Option<Arc<BindGuard>>,
        options: BindOptions,
    },
    Listener(Arc<TcpListener>),
    Conn(Arc<TcpConn>),
}

pub struct TcpSocket {
    tcpip: Arc<TcpIp>,
    wait_queue: Arc<WaitQueue>,
    state: Mutex<State>,
}

impl TcpSocket {
    pub fn new(tcpip: Arc<TcpIp>) -> Result<Arc<Self>, ErrorCode> {
        let wait_queue = Arc::new(WaitQueue::new());
        Ok(Arc::new(Self {
            tcpip,
            wait_queue,
            state: Mutex::new(State::Init {
                bind_guard: None,
                options: BindOptions::default(),
            }),
        }))
    }

    fn as_listener(&self) -> Result<Arc<TcpListener>, Errno> {
        match &*self.state.lock() {
            State::Listener(listener) => Ok(listener.clone()),
            _ => Err(Errno::EINVAL),
        }
    }

    fn as_conn(&self) -> Result<Arc<TcpConn>, Errno> {
        match &*self.state.lock() {
            State::Conn(conn) => Ok(conn.clone()),
            _ => Err(Errno::ENOTCONN),
        }
    }

    fn bind_options(&self) -> BindOptions {
        match &*self.state.lock() {
            State::Init { options, .. } => *options,
            _ => BindOptions::default(),
        }
    }

    /// `bind(2)` implementation.
    pub fn do_bind(&self, ip: Ipv4Addr, port: u16) -> Result<(), Errno> {
        let mut state = self.state.lock();
        let State::Init {
            bind_guard,
            options,
        } = &mut *state
        else {
            return Err(Errno::EINVAL);
        };

        if bind_guard.is_some() {
            // The socket is already bound to a port.
            return Err(Errno::EINVAL);
        }

        // FIXME: Reserve the port, not just checking if it's in use.
        *bind_guard = Some(self.tcpip.bind_tcp(ip, port, *options)?);
        Ok(())
    }

    /// `listen(2)` implementation.
    pub fn do_listen(&self, backlog: usize) -> Result<(), Errno> {
        let mut state = self.state.lock();
        match &mut *state {
            State::Init {
                bind_guard,
                options,
            } => {
                let bind_guard = match bind_guard {
                    Some(bind_guard) => bind_guard.clone(),
                    None => self.tcpip.bind_tcp(Ipv4Addr::UNSPECIFIED, 0, *options)?,
                };
                let listener = TcpListener::new(
                    self.tcpip.clone(),
                    self.wait_queue.clone(),
                    bind_guard,
                    backlog,
                )?;
                *state = State::Listener(listener);
            }
            State::Listener(listener) => {
                // Already listening. Update the backlog.
                listener.set_backlog(backlog);
            }
            _ => {
                // The socket is connected.
                return Err(Errno::EINVAL);
            }
        }

        Ok(())
    }

    /// `connect(2)` implementation.
    pub fn do_connect(
        &self,
        ctx: Context<'_>,
        remote: Endpoint,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        let conn = {
            let mut state = self.state.lock();
            match &*state {
                State::Init { bind_guard, .. } => {
                    // Start a handshake.
                    let wq = self.wait_queue.clone();
                    let conn = self.tcpip.connect_tcp(remote, bind_guard.clone(), wq)?;
                    *state = State::Conn(conn.clone());
                    conn
                }
                State::Conn(conn) if conn.is_connecting() => {
                    // Already connecting. Just wait for the handshake to
                    // complete.
                    conn.clone()
                }
                _ => {
                    return Err(Errno::EISCONN);
                }
            }
        };

        conn.wait_for_handshake(ctx, nonblocking)
    }
}

impl FileLike for TcpSocket {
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

    fn listen(&self, backlog: usize) -> Result<(), Errno> {
        self.do_listen(backlog)
    }

    fn connect(&self, ctx: Context<'_>, addr: SockAddr, nonblocking: bool) -> Result<(), Errno> {
        match addr {
            SockAddr::Inet { ip, port } => {
                let remote = Endpoint::new_remote(ip, port);
                self.do_connect(ctx, remote, nonblocking)
            }
            SockAddr::Unix { .. } => Err(Errno::EAFNOSUPPORT),
        }
    }

    fn setsockopt(&self, level: c_int, optname: c_int, optval: UserSlice<u8>) -> Result<(), Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_REUSEADDR) => {
                let value = optval.read_as::<c_int>()?;
                if let State::Init { options, .. } = &mut *self.state.lock() {
                    options.reuse_addr = value != 0;
                }
                Ok(())
            }
            (SOL_SOCKET, SO_REUSEPORT) => {
                let value = optval.read_as::<c_int>()?;
                if let State::Init { options, .. } = &mut *self.state.lock() {
                    options.reuse_port = value != 0;
                }
                Ok(())
            }
            (SOL_SOCKET, SO_LINGER) => {
                let conn = self.as_conn()?;
                conn.setsockopt(level, optname, optval)
            }
            (IPPROTO_TCP, TCP_NODELAY | TCP_CORK) => {
                // We always send data immediately.
                Ok(())
            }
            (SOL_SOCKET, SO_KEEPALIVE | SO_RCVBUF | SO_SNDBUF) => Ok(()),
            (IPPROTO_TCP, TCP_KEEPIDLE | TCP_KEEPINTVL | TCP_KEEPCNT) => Ok(()),
            (IPPROTO_TCP, TCP_QUICKACK | TCP_USER_TIMEOUT) => Ok(()),
            (IPPROTO_IP, IP_TOS | IP_TTL | IP_MTU_DISCOVER | IP_RECVERR) => Ok(()),
            _ => Err(Errno::ENOTSUP),
        }
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_ERROR) => {
                let State::Conn(conn) = &*self.state.lock() else {
                    return Ok(0);
                };

                conn.getsockopt(level, optname)
            }
            (SOL_SOCKET, SO_DOMAIN) => Ok(AF_INET),
            (SOL_SOCKET, SO_TYPE) => Ok(SOCK_STREAM),
            (SOL_SOCKET, SO_PROTOCOL) => Ok(IPPROTO_TCP),
            (SOL_SOCKET, SO_RCVBUF | SO_SNDBUF) => Ok(TCP_BUFFER_SIZE as c_int),
            (SOL_SOCKET, SO_REUSEADDR) => Ok(self.bind_options().reuse_addr as c_int),
            (SOL_SOCKET, SO_REUSEPORT) => Ok(self.bind_options().reuse_port as c_int),
            (IPPROTO_TCP, TCP_NODELAY) => Ok(1),
            _ => Err(Errno::ENOPROTOOPT),
        }
    }

    fn accept(&self, ctx: Context<'_>, nonblocking: bool) -> Result<Arc<dyn FileLike>, Errno> {
        let conn = self.as_listener()?.do_accept(ctx, nonblocking)?;
        Ok(conn)
    }

    fn readable_len(&self) -> Result<usize, Errno> {
        match &*self.state.lock() {
            State::Init { .. } => Ok(0),
            State::Listener(_) => Err(Errno::EINVAL),
            State::Conn(conn) => conn.readable_len(),
        }
    }

    fn poll(&self) -> Result<c_short, Errno> {
        match &*self.state.lock() {
            State::Init { .. } => Ok(0),
            State::Listener(listener) if listener.is_readable() => Ok(POLLIN),
            State::Listener(_) => Ok(0),
            State::Conn(conn) => FileLike::poll(conn.as_ref()),
        }
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.wait_queue)
    }

    fn peer_addr(&self) -> Result<SockAddr, Errno> {
        self.as_conn()?.peer_addr()
    }

    fn local_addr(&self) -> Result<SockAddr, Errno> {
        match &*self.state.lock() {
            State::Init {
                bind_guard: Some(bind_guard),
                ..
            } => Ok(bind_guard.local_addr()),
            State::Init { .. } => Ok(SockAddr::Inet { ip: 0, port: 0 }),
            State::Listener(listener) => Ok(listener.local_addr()),
            State::Conn(conn) => Ok(conn.local_addr()),
        }
    }

    fn linger(&self, ctx: Context<'_>) -> Result<(), Errno> {
        let conn = match &*self.state.lock() {
            State::Conn(conn) => conn.clone(),
            _ => return Ok(()),
        };

        conn.linger(ctx)
    }

    fn close(&self) {
        match &*self.state.lock() {
            State::Init { .. } => {}
            State::Listener(listener) => listener.close(),
            State::Conn(conn) => conn.do_close(),
        }
    }

    fn shutdown(&self, how: c_int) -> Result<(), Errno> {
        self.as_conn()?.do_shutdown(how)
    }

    fn recvmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<(RecvLen, SockAddr), Errno> {
        self.as_conn()?.recvmsg(ctx, buf, flags, nonblocking)
    }

    fn sendmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        dest: Option<SockAddr>,
        flags: c_int,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.as_conn()?.sendmsg(ctx, buf, dest, flags, nonblocking)
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.as_conn()?.read(ctx, buf, pos, nonblocking)
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.as_conn()?.write(ctx, buf, pos, append, nonblocking)
    }
}
