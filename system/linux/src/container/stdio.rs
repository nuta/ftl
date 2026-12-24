use alloc::sync::Arc;
use core::cmp::min;

use crate::net::TcpConn;
use crate::types::c_int;
use crate::types::c_short;
use crate::types::errno::Errno;
use crate::types::sys::poll::POLLOUT;
use crate::types::sys::stat::S_IFIFO;
use crate::types::sys::stat::Stat;
use crate::user::UserBuf;
use crate::vfs::ANON_FS;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::addr_as_ino;

const FRAME_PAYLOAD_MAX: usize = 2048;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum FrameKind {
    Stdout = 1,
    Stderr = 2,
    Exit = 3,
}

pub struct StdioConn(Arc<TcpConn>);

impl StdioConn {
    pub fn new(conn: Arc<TcpConn>) -> Self {
        Self(conn)
    }

    pub fn send_exit(&self, status: c_int) -> Result<(), Errno> {
        let [status0, status1] = (status as u16).to_le_bytes();
        let header = [FrameKind::Exit as u8, status0, status1];
        let mut empty = UserBuf::from_slice(&[]);
        self.0
            .write_atomic(Context::System, &header, &mut empty, 0, true)
    }

    pub fn close(&self) {
        self.0.close();
    }
}

impl Drop for StdioConn {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub struct StdioStream {
    conn: Arc<StdioConn>,
    kind: FrameKind,
}

impl StdioStream {
    pub fn new(conn: Arc<StdioConn>, kind: FrameKind) -> Self {
        Self { conn, kind }
    }
}

impl FileLike for StdioStream {
    fn fs(&self) -> &dyn FileSystem {
        &ANON_FS
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        _pos: &mut usize,
        _append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let len = min(buf.remaining(), FRAME_PAYLOAD_MAX);
        if len == 0 {
            return Ok(0);
        }

        let [len0, len1] = (len as u16).to_le_bytes();
        let header = [self.kind as u8, len0, len1];
        self.conn
            .0
            .write_atomic(ctx, &header, buf, len, nonblocking)?;

        Ok(len)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        Ok(POLLOUT)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFIFO | 0o600, 0))
    }
}
