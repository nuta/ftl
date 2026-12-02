use alloc::collections::VecDeque;
use core::cmp::min;

use ftl_types::error::ErrorCode;

pub(super) const TCP_BUFFER_SIZE: usize = 32 * 1024;

pub struct TcpBuffer {
    bytes: VecDeque<u8>,
}

impl TcpBuffer {
    pub fn new() -> Result<Self, ErrorCode> {
        let mut bytes = VecDeque::new();
        bytes
            .try_reserve_exact(TCP_BUFFER_SIZE)
            .map_err(|_| ErrorCode::OutOfMemory)?;
        Ok(Self { bytes })
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn readable_len(&self) -> usize {
        self.bytes.len()
    }

    pub fn writable_len(&self) -> usize {
        TCP_BUFFER_SIZE.saturating_sub(self.bytes.len())
    }

    /// Appends up to `writable_len()` bytes of `bytes` to the buffer.
    pub fn write(&mut self, bytes: &[u8]) -> usize {
        let len = min(bytes.len(), self.writable_len());
        self.bytes.extend(&bytes[..len]);
        len
    }

    /// Reads up to `len` bytes, and removes them from the buffer.
    pub fn read(&mut self, output: &mut [u8]) -> usize {
        let len = min(output.len(), self.readable_len());
        let (front, back) = self.bytes.as_slices();
        let front_len = min(len, front.len());
        output[..front_len].copy_from_slice(&front[..front_len]);
        output[front_len..len].copy_from_slice(&back[..len - front_len]);
        self.consume(len);
        len
    }

    /// Peeks up to `max_len` contiguous bytes from the buffer, starting at
    /// `offset`.
    pub fn peek(&self, offset: usize, max_len: usize) -> Option<&[u8]> {
        if max_len == 0 || offset >= self.readable_len() {
            return None;
        }

        let (front, back) = self.bytes.as_slices();
        let (slice, start) = if offset < front.len() {
            (front, offset)
        } else {
            (back, offset - front.len())
        };

        let end = min(start.saturating_add(max_len), slice.len());
        Some(&slice[start..end])
    }

    /// Discards first `len` bytes from the buffer.
    pub fn consume(&mut self, len: usize) {
        let len = min(len, self.readable_len());
        self.bytes.drain(..len);
    }

    pub fn clear(&mut self) {
        self.bytes.clear();
    }
}
