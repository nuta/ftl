use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cmp::min;
use core::mem;

use ftl::mutex::Mutex;

use crate::types::c_long;
use crate::types::c_short;
use crate::types::c_ulong;
use crate::types::errno::Errno;
use crate::types::sys::ioctl::ECHO;
use crate::types::sys::ioctl::ICANON;
use crate::types::sys::ioctl::ICRNL;
use crate::types::sys::ioctl::TCGETS;
use crate::types::sys::ioctl::TCSETS;
use crate::types::sys::ioctl::TCSETSF;
use crate::types::sys::ioctl::TCSETSW;
use crate::types::sys::ioctl::TIOCGWINSZ;
use crate::types::sys::ioctl::Termios;
use crate::types::sys::ioctl::VEOF;
use crate::types::sys::ioctl::VERASE;
use crate::types::sys::ioctl::VKILL;
use crate::types::sys::ioctl::WinSize;
use crate::types::sys::poll::POLLIN;
use crate::types::sys::stat::S_IFCHR;
use crate::types::sys::stat::Stat;
use crate::user::UserBuf;
use crate::user::UserBufMut;
use crate::user::UserPtr;
use crate::vfs::Context;
use crate::vfs::DEV_FS;
use crate::vfs::FileLike;
use crate::vfs::FileSystem;
use crate::vfs::addr_as_ino;
use crate::wait_queue::WaitQueue;

const LINE_MAX: usize = 4095;
const READ_CHUNK_SIZE: usize = 256;

struct LineBuffer {
    editing: Vec<u8>,
    ready_lines: VecDeque<Vec<u8>>,
}

impl LineBuffer {
    fn new() -> Self {
        Self {
            editing: Vec::new(),
            ready_lines: VecDeque::new(),
        }
    }

    fn is_readable(&self) -> bool {
        !self.ready_lines.is_empty()
    }

    fn push(&mut self, byte: u8) -> Result<(), Errno> {
        self.editing.push(byte);
        Ok(())
    }

    fn commit(&mut self) -> Result<(), Errno> {
        let line = mem::take(&mut self.editing);
        self.ready_lines.push_back(line);
        Ok(())
    }

    fn read_line(&mut self, buf: &mut UserBufMut<'_>) -> Result<Option<usize>, Errno> {
        let Some(line) = self.ready_lines.front_mut() else {
            return Ok(None);
        };

        // Copy the line to the buffer, and remove the read characters.
        let n = buf.write(line)?;
        line.drain(..n);
        if line.is_empty() {
            self.ready_lines.pop_front();
        }

        Ok(Some(n))
    }

    fn write(&mut self, termios: &Termios, byte: u8) -> Result<Echo, Errno> {
        let byte = apply_icrnl(termios, byte);
        // Backspace: erase the last character.
        if byte == termios.c_cc[VERASE] {
            if self.editing.pop().is_none() {
                return Ok(Echo::Nothing);
            }

            return Ok(Echo::Erase(1));
        }

        // Kill: erase the entire line.
        if byte == termios.c_cc[VKILL] {
            let len = self.editing.len();
            self.editing.clear();
            return Ok(Echo::Erase(len));
        }

        // EOF: commit the line and stop editing.
        if byte == termios.c_cc[VEOF] {
            self.commit()?;
            return Ok(Echo::Nothing);
        }

        // Newline: commit the line.
        if byte == b'\n' {
            self.push(byte)?;
            self.commit()?;
            return Ok(Echo::Byte(byte));
        }

        if self.editing.len() >= LINE_MAX {
            return Ok(Echo::Nothing);
        }

        // Normal byte: add the byte to the line as is.
        self.push(byte)?;
        Ok(Echo::Byte(byte))
    }
}

/// Translates `\r` to `\n` if `ICRNL` is set.
#[inline(always)]
fn apply_icrnl(termios: &Termios, byte: u8) -> u8 {
    if byte == b'\r' && termios.c_iflag & ICRNL != 0 {
        return b'\n';
    }

    byte
}

enum Echo {
    /// Do nothing.
    Nothing,
    /// Echo the byte.
    Byte(u8),
    /// Erase the last N characters on the screen (e.g. backspace).
    Erase(usize),
}

pub struct Tty {
    inner: Arc<dyn FileLike>,
    termios: Mutex<Termios>,
    line_buffer: Mutex<LineBuffer>,
}

impl Tty {
    pub fn new(inner: Arc<dyn FileLike>) -> Self {
        Self {
            inner,
            termios: Mutex::new(Termios::new()),
            line_buffer: Mutex::new(LineBuffer::new()),
        }
    }

    /// Reads in the raw mode (line editing disabled).
    fn read_raw(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        if let Some(n) = self.line_buffer.lock().read_line(buf)? {
            // Read the buffered bytes if any.
            return Ok(n);
        }

        let mut chunk = [0u8; READ_CHUNK_SIZE];
        let chunk_len = min(buf.remaining(), chunk.len());
        let mut chunk_buf = UserBufMut::from_slice(&mut chunk[..chunk_len]);
        let n = self.inner.read(ctx, &mut chunk_buf, pos, nonblocking)?;
        let termios = *self.termios.lock();
        for byte in &mut chunk[..n] {
            *byte = apply_icrnl(&termios, *byte);
            self.echo(ctx, &termios, Echo::Byte(*byte), pos, nonblocking);
        }

        buf.write(&chunk[..n])
    }

    /// Reads in canonical mode (line editing enabled).
    fn read_canonical(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        loop {
            if let Some(n) = self.line_buffer.lock().read_line(buf)? {
                return Ok(n);
            }

            let mut raw = [0; 128];
            let mut raw_buf = UserBufMut::from_slice(&mut raw);
            let n = self.inner.read(ctx, &mut raw_buf, pos, nonblocking)?;
            if n == 0 {
                return Ok(0);
            }

            let termios = *self.termios.lock();
            for byte in &raw[..n] {
                let echo = self.line_buffer.lock().write(&termios, *byte)?;
                self.echo(ctx, &termios, echo, pos, nonblocking);
            }
        }
    }

    /// Writes the echo back to the terminal.
    fn echo(
        &self,
        ctx: Context<'_>,
        termios: &Termios,
        echo: Echo,
        pos: &mut usize,
        nonblocking: bool,
    ) {
        if termios.c_lflag & ECHO == 0 {
            return;
        }

        match echo {
            Echo::Nothing => {}
            Echo::Byte(byte) => {
                let printable = !byte.is_ascii_control() || byte == b'\n' || byte == b'\t';
                if printable {
                    let text = [byte];
                    let mut buf = UserBuf::from_slice(&text);
                    let _ = self.inner.write(ctx, &mut buf, pos, false, nonblocking);
                }
            }
            Echo::Erase(count) => {
                for _ in 0..count {
                    // Erase a previous character:
                    // - \x08: Move the cursor back (backspace).
                    // - ' ': Replace the character with a space. Cursor moves forward.
                    // - \x08: Move the cursor back again (backspace).
                    let mut buf = UserBuf::from_slice(b"\x08 \x08");
                    let _ = self.inner.write(ctx, &mut buf, pos, false, nonblocking);
                }
            }
        }
    }
}

impl FileLike for Tty {
    fn fs(&self) -> &dyn FileSystem {
        &DEV_FS
    }

    fn read(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBufMut<'_>,
        pos: &mut usize,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        let termios = *self.termios.lock();
        if termios.c_lflag & ICANON != 0 {
            self.read_canonical(ctx, buf, pos, nonblocking)
        } else {
            self.read_raw(ctx, buf, pos, nonblocking)
        }
    }

    fn write(
        &self,
        ctx: Context<'_>,
        buf: &mut UserBuf<'_>,
        pos: &mut usize,
        append: bool,
        nonblocking: bool,
    ) -> Result<usize, Errno> {
        self.inner.write(ctx, buf, pos, append, nonblocking)
    }

    fn poll(&self) -> Result<c_short, Errno> {
        let mut status = self.inner.poll()?;
        if self.line_buffer.lock().is_readable() {
            status |= POLLIN;
        }

        Ok(status)
    }

    fn stat(&self) -> Result<Stat, Errno> {
        Ok(Stat::new(addr_as_ino(self), S_IFCHR | 0o620, 0))
    }

    fn ioctl(&self, cmd: c_ulong, arg: usize) -> Result<c_long, Errno> {
        if arg == 0 {
            return Err(Errno::EFAULT);
        }

        match cmd {
            TCGETS => {
                let termios = *self.termios.lock();
                UserPtr::<Termios>::new(arg).write(&termios)?;
            }
            TCSETS | TCSETSW | TCSETSF => {
                let termios = UserPtr::<Termios>::new(arg).read()?;
                *self.termios.lock() = termios;
            }
            TIOCGWINSZ => {
                // A hard-coded value to make ioctl work.
                let winsize = WinSize {
                    ws_row: 24,
                    ws_col: 80,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };

                UserPtr::<WinSize>::new(arg).write(&winsize)?;
            }
            _ => return Err(Errno::ENOTTY),
        }

        Ok(0)
    }

    fn wait_queue(&self) -> Option<&WaitQueue> {
        self.inner.wait_queue()
    }
}
