use core::cmp::min;

use ftl::blk::Blk;
use ftl::poll::Poll;
use ftl::quota::Quota;
use ftl::vmo::Vmo;
use ftl_types::error::ErrorCode;
use ftl_utils::alignment::align_down;
use ftl_utils::alignment::align_up;

use crate::types::errno::Errno;
use crate::user::Copied;
use crate::user::UserBufMut;
use crate::vm::PAGE_SIZE;

/// The size of our bounce buffer.
const IO_BUFFER_SIZE: usize = 32 * 1024;

pub trait Disk: Send {
    fn capacity(&self) -> u64;
    fn read(&self, offset: usize, len: usize, buf: &mut UserBufMut<'_>) -> Result<Copied, Errno>;
}

pub struct EmbeddedDisk(&'static [u8]);

impl EmbeddedDisk {
    pub fn new(data: &'static [u8]) -> Self {
        Self(data)
    }
}

impl Disk for EmbeddedDisk {
    fn capacity(&self) -> u64 {
        self.0.len() as u64
    }

    fn read(&self, offset: usize, len: usize, buf: &mut UserBufMut<'_>) -> Result<Copied, Errno> {
        let Some(end) = offset.checked_add(len) else {
            return Err(Errno::EIO);
        };

        let Some(src) = self.0.get(offset..end) else {
            return Err(Errno::EIO);
        };

        buf.try_write(src)
    }
}

pub struct BlkDisk {
    blk: Blk,
    poll: Poll,
    buffer: Vmo,
    block_size: usize,
    capacity: u64,
}

impl BlkDisk {
    pub fn new(quota: &Quota, blk: Blk) -> Result<Self, Errno> {
        let info = blk.info()?;
        if info.block_size > PAGE_SIZE {
            return Err(Errno::EIO);
        }

        let Some(capacity) = info.num_blocks.checked_mul(info.block_size as u64) else {
            return Err(Errno::EIO);
        };

        let poll = Poll::create()?;
        let buffer = Vmo::create_zeroed(quota, IO_BUFFER_SIZE)?;
        Ok(Self {
            blk,
            poll,
            buffer,
            block_size: info.block_size,
            capacity,
        })
    }

    fn wait(&self) -> Result<(), Errno> {
        loop {
            match self.blk.subscribe(&self.poll) {
                Ok(completion) => {
                    completion.result?;
                    return Ok(());
                }
                Err(ErrorCode::Empty) => {
                    self.poll.wait()?;
                }
                Err(err) => {
                    return Err(err.into());
                }
            }
        }
    }
}

impl Disk for BlkDisk {
    fn capacity(&self) -> u64 {
        self.capacity
    }

    fn read(&self, offset: usize, len: usize, buf: &mut UserBufMut<'_>) -> Result<Copied, Errno> {
        let mut total_len = 0;
        while total_len < len {
            let pos = offset + total_len;
            let start = align_down(pos, self.block_size);
            let skip = pos - start;
            let remaining = len - total_len;
            let read_len = min(align_up(skip + remaining, PAGE_SIZE), IO_BUFFER_SIZE);

            let Some(end) = start.checked_add(read_len) else {
                return Err(Errno::EIO);
            };

            if end as u64 > self.capacity {
                return Err(Errno::EIO);
            }

            let block = (start / self.block_size) as u64;
            self.blk.read(block, &self.buffer, 0, read_len, 0)?;
            self.wait()?;

            let copy_len = min(read_len - skip, remaining);
            match buf.write_from_vmo(&self.buffer, skip, copy_len)? {
                Copied::All(n) => {
                    total_len += n;
                }
                Copied::UntilFault(n) => {
                    return Ok(Copied::UntilFault(total_len + n));
                }
            }
        }

        Ok(Copied::All(total_len))
    }
}
