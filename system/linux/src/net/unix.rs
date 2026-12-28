use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl::mutex::Mutex;

use crate::types::c_int;
use crate::types::c_long;
use crate::types::c_short;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::ioctl::FIOASYNC;
use crate::types::sys::poll::POLLERR;
use crate::types::sys::poll::POLLHUP;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::poll::POLLRDHUP;
use crate::types::sys::socket::AF_UNIX;
use crate::types::sys::socket::SHUT_RD;
use crate::types::sys::socket::SHUT_RDWR;
use crate::types::sys::socket::SHUT_WR;
use crate::types::sys::socket::SO_DOMAIN;
use crate::types::sys::socket::SO_ERROR;
use crate::types::sys::socket::SO_PROTOCOL;
use crate::types::sys::socket::SO_REUSEADDR;
use crate::types::sys::socket::SO_TYPE;
use crate::types::sys::socket::SOCK_SEQPACKET;
use crate::types::sys::socket::SOCK_STREAM;
use crate::types::sys::socket::SOL_SOCKET;
use crate::types::sys::socket::SockAddr;
use crate::types::sys::stat::S_IFSOCK;
use crate::types::sys::stat::Stat;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::user::UserSlice;
use crate::vfs::ANON_FS;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::INode;
use crate::vfs::RecvFlags;
use crate::vfs::RecvLen;
use crate::vfs::addr_as_ino;
use crate::wait_queue::WaitQueue;

const BUFFER_CAPACITY: usize = 65536;

#[derive(Clone, Copy)]
pub enum UnixSocketKind {
    Stream,
    SeqPacket,
}

enum Buffer {
    Stream(VecDeque<u8>),
    SeqPacket {
        messages: VecDeque<Vec<u8>>,
        total_len: usize,
    },
}

impl Buffer {
    fn new(kind: UnixSocketKind) -> Self {
        match kind {
            UnixSocketKind::Stream => Self::Stream(VecDeque::new()),
            UnixSocketKind::SeqPacket => {
                Self::SeqPacket {
                    messages: VecDeque::new(),
                    total_len: 0,
                }
            }
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Stream(bytes) => bytes.len(),
            Self::SeqPacket { total_len, .. } => *total_len,
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads from the buffer. Returns `EAGAIN` if empty.
    fn read(&mut self, buf: &mut UserBufMut<'_>, flags: RecvFlags) -> Result<RecvLen, Errno> {
        match self {
            Self::Stream(bytes) => {
                if bytes.is_empty() {
                    return Err(Errno::EAGAIN);
                }

                let n = buf.write_from_deque(bytes, bytes.len())?;
                if !flags.peek() {
                    bytes.drain(..n);
                }

                Ok(RecvLen {
                    copied_len: n,
                    message_len: n,
                })
            }
            Self::SeqPacket {
                messages,
                total_len,
            } => {
                let Some(message) = messages.front() else {
                    return Err(Errno::EAGAIN);
                };

                // Discard the rest of the message if `buf` is too short.
                let len = RecvLen {
                    copied_len: buf.write(message)?,
                    message_len: message.len(),
                };
                if !flags.peek() {
                    *total_len -= len.message_len;
                    messages.pop_front();
                }

                Ok(len)
            }
        }
    }

    /// Writes to the buffer. Returns `EAGAIN` if full.
    fn write(&mut self, buf: &mut UserBuf<'_>) -> Result<usize, Errno> {
        let writable_len = BUFFER_CAPACITY.saturating_sub(self.len());
        match self {
            Self::Stream(bytes) => {
                if writable_len == 0 {
                    return Err(Errno::EAGAIN);
                }

                buf.read_to_deque(bytes, writable_len)
            }
            Self::SeqPacket {
                messages,
                total_len,
            } => {
                let message_len = buf.remaining();
                if message_len > BUFFER_CAPACITY {
                    return Err(Errno::EMSGSIZE);
                }

                if message_len > writable_len {
                    return Err(Errno::EAGAIN);
                }

                let message = buf.read_to_vec()?;
                let n = message.len();
                *total_len += n;
                messages.push_back(message);
                Ok(n)
            }
        }
    }
}

struct StreamMutable {
    buffer: Buffer,
    /// `false` if the receiver side has closed the socket, and writes fail
    /// with EPIPE.
    reader_open: bool,
    /// `false` if the sender side has closed or shut down writing, and reads
    /// return EOF once the buffer is drained.
    writer_open: bool,
}

struct Stream {
    mutable: Mutex<StreamMutable>,
}

impl Stream {
    fn new(kind: UnixSocketKind) -> Arc<Self> {
        Arc::new(Self {
            mutable: Mutex::new(StreamMutable {
                buffer: Buffer::new(kind),
                reader_open: true,
                writer_open: true,
            }),
        })
    }

    /// Reads from the stream. Returns 0 on EOF, or `EAGAIN` if empty.
    fn try_read(&self, buf: &mut UserBufMut<'_>, flags: RecvFlags) -> Result<RecvLen, Errno> {
        let mut mutable = self.mutable.lock();
        match mutable.buffer.read(buf, flags) {
            Err(Errno::EAGAIN) => {}
            result => return result,
        }

        if !mutable.writer_open || !mutable.reader_open {
            return Ok(RecvLen {
                copied_len: 0,
                message_len: 0,
            });
        }

        Err(Errno::EAGAIN)
    }

    /// Writes to the stream. Returns `EAGAIN` if full.
    fn try_write(&self, buf: &mut UserBuf<'_>) -> Result<usize, Errno> {
        let mut mutable = self.mutable.lock();
        if !mutable.writer_open {
            return Err(Errno::EPIPE);
        }

        if !mutable.reader_open {
            return Err(Errno::EPIPE);
        }

        mutable.buffer.write(buf)
    }

    fn close_reader(&self) {
        self.mutable.lock().reader_open = false;
    }

    fn close_writer(&self) {
        self.mutable.lock().writer_open = false;
    }
}

struct Connection {
    rx: Arc<Stream>,
    tx: Arc<Stream>,
    peer_wait_queue: Arc<WaitQueue>,
    /// The bound path of the peer. Empty if unnamed.
    peer_path: Arc<[u8]>,
}

impl Connection {
    fn pair(
        kind: UnixSocketKind,
        wq_a: Arc<WaitQueue>,
        path_a: Arc<[u8]>,
        wq_b: Arc<WaitQueue>,
        path_b: Arc<[u8]>,
    ) -> (Arc<Self>, Arc<Self>) {
        let a_to_b = Stream::new(kind);
        let b_to_a = Stream::new(kind);
        let a = Arc::new(Self {
            rx: b_to_a.clone(),
            tx: a_to_b.clone(),
            peer_wait_queue: wq_b,
            peer_path: path_b,
        });
        let b = Arc::new(Self {
            rx: a_to_b,
            tx: b_to_a,
            peer_wait_queue: wq_a,
            peer_path: path_a,
        });
        (a, b)
    }

    fn poll(&self) -> c_short {
        let mut status = 0;

        // Don't lock rx and tx at the same time. The lock order is opposite in
        // the peer.
        let rx_open = {
            let rx = self.rx.mutable.lock();
            if !rx.buffer.is_empty() {
                status |= POLLIN;
            }

            let rx_open = rx.reader_open && rx.writer_open;
            if !rx_open {
                status |= POLLIN | POLLRDHUP;
            }

            rx_open
        };

        let tx_open = {
            let tx = self.tx.mutable.lock();
            if tx.buffer.len() < BUFFER_CAPACITY {
                status |= POLLOUT;
            }

            tx.reader_open && tx.writer_open
        };

        // POLLHUP when the connection is closed in both directions.
        if !rx_open && !tx_open {
            status |= POLLHUP;
        }

        status
    }
}

enum State {
    Init,
    Listening {
        backlog: VecDeque<Arc<UnixSocket>>,
        max_backlog: usize,
    },
    Connecting,
    Connected(Arc<Connection>),
    Closed,
}

struct Attrs {
    mode: u32,
    uid: u32,
    gid: u32,
}

pub struct UnixSocket {
    kind: UnixSocketKind,
    wait_queue: Arc<WaitQueue>,
    state: Mutex<State>,
    /// The bound path. `None` if unnamed.
    path: Mutex<Option<Arc<[u8]>>>,
    attrs: Mutex<Attrs>,
}

impl UnixSocket {
    /// Creates an unconnected socket.
    pub fn new() -> Result<Arc<Self>, Errno> {
        let wait_queue = Arc::new(WaitQueue::new()?);
        Ok(Self::do_new(
            UnixSocketKind::Stream,
            wait_queue,
            None,
            State::Init,
        ))
    }

    /// Creates a pair of sockets connected to each other.
    pub fn pair(kind: UnixSocketKind) -> Result<(Arc<Self>, Arc<Self>), Errno> {
        let wq_a = Arc::new(WaitQueue::new()?);
        let wq_b = Arc::new(WaitQueue::new()?);
        let (conn_a, conn_b) = Connection::pair(
            kind,
            wq_a.clone(),
            Arc::from([]),
            wq_b.clone(),
            Arc::from([]),
        );
        let a = Self::do_new(kind, wq_a, None, State::Connected(conn_a));
        let b = Self::do_new(kind, wq_b, None, State::Connected(conn_b));
        Ok((a, b))
    }

    fn do_new(
        kind: UnixSocketKind,
        wait_queue: Arc<WaitQueue>,
        path: Option<Arc<[u8]>>,
        state: State,
    ) -> Arc<Self> {
        Arc::new(Self {
            kind,
            wait_queue,
            state: Mutex::new(state),
            path: Mutex::new(path),
            attrs: Mutex::new(Attrs {
                mode: 0o777,
                uid: 0,
                gid: 0,
            }),
        })
    }

    /// Returns the bound path, or an empty one if unnamed.
    fn bound_path(&self) -> Arc<[u8]> {
        match &*self.path.lock() {
            Some(path) => path.clone(),
            None => Arc::from([]),
        }
    }

    fn conn(&self) -> Result<Arc<Connection>, Errno> {
        match &*self.state.lock() {
            State::Connected(conn) => Ok(conn.clone()),
            _ => Err(Errno::ENOTCONN),
        }
    }

    /// Closes the reader side of the connection.
    ///
    /// Our reads return EOF once the buffer is empty, and the peer's writes
    /// fail with EPIPE.
    fn close_rx(&self, conn: &Connection) {
        conn.rx.close_reader();

        // Wake up our blocked readers. They will see EOF.
        self.wait_queue.notify(Some(POLLIN | POLLRDHUP));

        // Wake up the peer's blocked writers. They will fail with EPIPE.
        conn.peer_wait_queue.notify(Some(POLLOUT | POLLERR));
    }

    /// Closes the writer side of the connection.
    ///
    /// The peer's reads return EOF once the buffer is empty.
    fn close_tx(&self, conn: &Connection) {
        conn.tx.close_writer();

        // Wake up our blocked writers. They will fail with EPIPE.
        self.wait_queue.notify(Some(POLLOUT | POLLERR));

        // Wake up the peer's blocked readers. They will see EOF.
        conn.peer_wait_queue
            .notify(Some(POLLIN | POLLRDHUP | POLLHUP));
    }

    fn do_read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<RecvLen, Errno> {
        let conn = self.conn()?;
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            match conn.rx.try_read(buf, flags) {
                Ok(len) => {
                    drop(sleep_guard);
                    if !flags.peek() {
                        conn.peer_wait_queue.notify(Some(POLLOUT));
                    }

                    return Ok(len);
                }
                Err(Errno::EAGAIN) => {}
                Err(err) => return Err(err),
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

    fn do_write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let conn = self.conn()?;
        if buf.remaining() == 0 {
            return Ok(0);
        }

        let sleep_guard = ctx.guard(&self.wait_queue);
        let mut written_len = 0;
        loop {
            match conn.tx.try_write(buf) {
                Ok(n) => {
                    written_len += n;
                    conn.peer_wait_queue.notify(Some(POLLIN));
                    if nonblocking || buf.remaining() == 0 {
                        return Ok(written_len);
                    }

                    continue;
                }
                Err(Errno::EAGAIN) => {}
                Err(_) if written_len > 0 => {
                    return Ok(written_len);
                }
                Err(err) => {
                    return Err(err);
                }
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                if written_len > 0 {
                    return Ok(written_len);
                }

                return Err(Errno::EINTR);
            }

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    /// Enqueues a new connection to the socket.
    ///
    /// Blocks if the backlog is full.
    fn enqueue(
        &self,
        ctx: Context<'_>,
        listener: &UnixSocket,
        nonblocking: bool,
    ) -> Result<Arc<Connection>, Errno> {
        let client_path = self.bound_path();
        let sleep_guard = ctx.guard(&listener.wait_queue);
        loop {
            match listener.try_enqueue(self.wait_queue.clone(), client_path.clone()) {
                Err(Errno::EAGAIN) => {}
                result => return result,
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

    /// Tries to enqueue a connection to the socket. Returns `EAGAIN` if the
    /// backlog is full (i.e. non-blocking).
    fn try_enqueue(
        &self,
        client_wq: Arc<WaitQueue>,
        client_path: Arc<[u8]>,
    ) -> Result<Arc<Connection>, Errno> {
        let mut state = self.state.lock();
        let State::Listening {
            backlog,
            max_backlog,
        } = &mut *state
        else {
            // Not listening or closed.
            return Err(Errno::ECONNREFUSED);
        };

        if backlog.len() > *max_backlog {
            return Err(Errno::EAGAIN);
        }

        let server_wq = Arc::new(WaitQueue::new()?);
        let server_path = self.bound_path();
        let (client_conn, server_conn) = Connection::pair(
            UnixSocketKind::Stream,
            client_wq,
            client_path,
            server_wq.clone(),
            server_path.clone(),
        );
        let server = Self::do_new(
            UnixSocketKind::Stream,
            server_wq,
            Some(server_path),
            State::Connected(server_conn),
        );

        backlog.push_back(server);
        drop(state);

        self.wait_queue.notify(Some(POLLIN));
        Ok(client_conn)
    }
}

impl FileLike for UnixSocket {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn open(&self, _ctx: Context<'_>) -> Result<Option<Arc<dyn FileLike>>, Errno> {
        // Linux returns ENXIO for open(2) on Unix domain sockets.
        Err(Errno::ENXIO)
    }

    fn bind(self: Arc<Self>, ctx: Context<'_>, addr: SockAddr) -> Result<(), Errno> {
        let SockAddr::Unix { path } = addr else {
            return Err(Errno::EINVAL);
        };

        let Context::Thread { process, .. } = ctx else {
            return Err(Errno::EINVAL);
        };

        let mut bound_path = self.path.lock();
        if bound_path.is_some() {
            return Err(Errno::EINVAL);
        }

        let (parent, name) = process.lookup_parent(&path, None)?;
        let INode::Dir(dir) = parent.inode() else {
            return Err(Errno::ENOTDIR);
        };

        // Link the socket itself to the path. connect(2) looks it up and
        // unlink(2) removes it. If the path already exists, the address is
        // in use.
        match dir.link(name, INode::File(self.clone())) {
            Ok(()) => {}
            Err(Errno::EEXIST) => return Err(Errno::EADDRINUSE),
            Err(err) => return Err(err),
        }

        *bound_path = Some(path);
        Ok(())
    }

    fn listen(&self, backlog: usize) -> Result<(), Errno> {
        let mut state = self.state.lock();
        match &mut *state {
            State::Init => {
                *state = State::Listening {
                    backlog: VecDeque::new(),
                    max_backlog: backlog,
                };
                Ok(())
            }
            State::Listening { max_backlog, .. } => {
                *max_backlog = backlog;
                Ok(())
            }
            _ => Err(Errno::EINVAL),
        }
    }

    fn accept(&self, ctx: Context<'_>, nonblocking: bool) -> Result<Arc<dyn FileLike>, Errno> {
        let sleep_guard = ctx.guard(&self.wait_queue);
        loop {
            let mut state = self.state.lock();
            let State::Listening { backlog, .. } = &mut *state else {
                return Err(Errno::EINVAL);
            };

            if let Some(socket) = backlog.pop_front() {
                drop(state);

                // Wake up threads blocked in UnixSocket::enqueue().
                self.wait_queue.notify(Some(POLLOUT));
                return Ok(socket);
            }

            if nonblocking {
                return Err(Errno::EAGAIN);
            }

            if sleep_guard.is_interrupted() {
                return Err(Errno::EINTR);
            }

            drop(state);

            if !sleep_guard.is_subscribed() {
                sleep_guard.subscribe()?;
                continue;
            }

            sleep_guard.wait()?;
        }
    }

    fn connect(&self, ctx: Context<'_>, addr: SockAddr, nonblocking: bool) -> Result<(), Errno> {
        let SockAddr::Unix { path } = addr else {
            return Err(Errno::EINVAL);
        };

        let Context::Thread { process, .. } = ctx else {
            return Err(Errno::EINVAL);
        };

        let pnode = process.lookup_path(&path, None)?;
        let INode::File(file) = pnode.inode() else {
            return Err(Errno::ECONNREFUSED);
        };

        // Mark this socket as connecting, so that concurrent connects fail with
        // EISCONN.
        {
            let mut state = self.state.lock();
            match &*state {
                State::Init => {}
                State::Connecting | State::Connected(_) => {
                    return Err(Errno::EISCONN);
                }
                _ => {
                    return Err(Errno::EINVAL);
                }
            }

            *state = State::Connecting;
        }

        // Don't hold the `state` lock when enqueueing, since the lock order is
        // not always the same:
        //
        //   Thread 1                   Thread 2
        //   bind(a, "/tmp/a")          bind(b, "/tmp/b")
        //   connect(a, "/tmp/b")       connect(b, "/tmp/a")
        //     locks a (self.state)       locks b (self.state)
        //     locks b (listener.state)   locks a (listener.state)
        if let Err(err) = file.connect_unix(ctx, self, nonblocking) {
            *self.state.lock() = State::Init;
            return Err(err);
        }

        Ok(())
    }

    fn peer_addr(&self) -> Result<SockAddr, Errno> {
        let conn = self.conn()?;
        let path = conn.peer_path.clone();
        Ok(SockAddr::Unix { path })
    }

    fn local_addr(&self) -> Result<SockAddr, Errno> {
        let path = self.bound_path();
        Ok(SockAddr::Unix { path })
    }

    fn recvmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        flags: RecvFlags,
        nonblocking: bool,
    ) -> Result<(RecvLen, SockAddr), Errno> {
        let addr = self.peer_addr()?;
        let len = self.do_read(ctx, buf, flags, nonblocking)?;
        Ok((len, addr))
    }

    fn setsockopt(
        &self,
        level: c_int,
        optname: c_int,
        _optval: UserSlice<u8>,
    ) -> Result<(), Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_REUSEADDR) => Ok(()),
            _ => Err(Errno::ENOTSUP),
        }
    }

    fn getsockopt(&self, level: c_int, optname: c_int) -> Result<c_int, Errno> {
        match (level, optname) {
            (SOL_SOCKET, SO_ERROR) => Ok(0),
            (SOL_SOCKET, SO_DOMAIN) => Ok(AF_UNIX),
            (SOL_SOCKET, SO_TYPE) => {
                match self.kind {
                    UnixSocketKind::Stream => Ok(SOCK_STREAM),
                    UnixSocketKind::SeqPacket => Ok(SOCK_SEQPACKET),
                }
            }
            (SOL_SOCKET, SO_PROTOCOL) => Ok(0),
            _ => Err(Errno::ENOPROTOOPT),
        }
    }

    fn sendmsg(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _dest: Option<SockAddr>,
        _flags: c_int,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.do_write(ctx, buf, nonblocking)
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        _pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        if buf.remaining() == 0 {
            return Ok(0);
        }

        let len = self.do_read(ctx, buf, RecvFlags::empty(), nonblocking)?;
        Ok(len.copied_len)
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.do_write(ctx, buf, nonblocking)
    }

    fn shutdown(&self, how: c_int) -> Result<(), Errno> {
        let conn = self.conn()?;
        match how {
            SHUT_RD => self.close_rx(&conn),
            SHUT_WR => self.close_tx(&conn),
            SHUT_RDWR => {
                self.close_rx(&conn);
                self.close_tx(&conn);
            }
            _ => return Err(Errno::EINVAL),
        }

        Ok(())
    }

    fn close(&self) {
        let state = core::mem::replace(&mut *self.state.lock(), State::Closed);
        match state {
            State::Connected(conn) => {
                self.close_rx(&conn);
                self.close_tx(&conn);
            }
            State::Listening { backlog, .. } => {
                for socket in backlog {
                    socket.close();
                }

                // Wake up threads blocked in UnixSocket::enqueue(). They will
                // fail with ECONNREFUSED.
                self.wait_queue.notify(None);
            }
            State::Init | State::Connecting | State::Closed => {}
        }
    }

    fn ioctl(&self, cmd: c_ulong, _arg: usize) -> Result<c_long, Errno> {
        match cmd {
            // TODO: We don't support SIGIO, but nginx requires this to succeed.
            FIOASYNC => Ok(0),
            _ => Err(Errno::ENOTTY),
        }
    }

    fn readable_len(&self) -> Result<usize, Errno> {
        match &*self.state.lock() {
            State::Connected(conn) => Ok(conn.rx.mutable.lock().buffer.len()),
            State::Listening { .. } => Err(Errno::EINVAL),
            _ => Ok(0),
        }
    }

    fn poll(&self) -> Result<c_short, Errno> {
        let conn = match &*self.state.lock() {
            State::Connected(conn) => conn.clone(),
            State::Listening { backlog, .. } if !backlog.is_empty() => {
                // There are connections to accept.
                return Ok(POLLIN);
            }
            State::Init | State::Connecting => return Ok(POLLOUT | POLLHUP),
            _ => return Ok(0),
        };

        Ok(conn.poll())
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        Some(&self.wait_queue)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        let attrs = self.attrs.lock();
        let mut stat = Stat::new(addr_as_ino(self), S_IFSOCK | attrs.mode, 0);
        stat.st_uid = attrs.uid;
        stat.st_gid = attrs.gid;
        Ok(stat)
    }

    fn chmod(&self, mode: u32) -> Result<(), Errno> {
        self.attrs.lock().mode = mode & 0o7777;
        Ok(())
    }

    fn chown(&self, uid: Option<u32>, gid: Option<u32>) -> Result<(), Errno> {
        let mut attrs = self.attrs.lock();
        if let Some(uid) = uid {
            attrs.uid = uid;
        }

        if let Some(gid) = gid {
            attrs.gid = gid;
        }

        Ok(())
    }

    fn connect_unix(
        &self,
        ctx: Context<'_>,
        client: &UnixSocket,
        nonblocking: bool,
    ) -> Result<(), Errno> {
        let conn = client.enqueue(ctx, self, nonblocking)?;
        *client.state.lock() = State::Connected(conn);
        Ok(())
    }
}
