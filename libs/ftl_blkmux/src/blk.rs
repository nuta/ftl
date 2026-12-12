use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_types::error::ErrorCode;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::device::Device;
use crate::device::Request;

pub trait Notify<C> {
    fn notify(&self, ctx: &C) -> Result<(), ErrorCode>;
}

pub trait Buffer {
    const PAGE_SIZE: usize;

    /// Returns the physical address of the `index`-th page.
    fn page_paddr(&self, index: usize) -> Result<usize, ErrorCode>;
}

struct Mutable<N, C> {
    /// The number of inflight requests.
    num_inflights: usize,
    /// Completed requests.
    completed: VecDeque<(C, Result<(), ErrorCode>)>,
    /// Notified when a request is completed.
    notifier: Option<N>,
}

pub struct Blk<N, C> {
    device: Arc<Device<N, C>>,
    mutable: SpinLock<Mutable<N, C>>,
}

impl<N: Notify<C>, C> Blk<N, C> {
    pub fn new(device: Arc<Device<N, C>>) -> Result<Self, ErrorCode> {
        let mut completed = VecDeque::new();
        completed
            .try_reserve_exact(device.max_inflights)
            .map_err(|_| ErrorCode::OutOfMemory)?;

        Ok(Self {
            device,
            mutable: SpinLock::new(Mutable {
                num_inflights: 0,
                completed,
                notifier: None,
            }),
        })
    }

    pub fn block_size(&self) -> usize {
        self.device.block_size
    }

    pub fn num_blocks(&self) -> u64 {
        self.device.num_blocks
    }

    /// Creates a new blk on the same device.
    ///
    /// This is different from `Arc::clone` of `Arc<Blk>` because the new blk
    /// has its own state such as completion queue.
    pub fn share(&self) -> Result<Self, ErrorCode> {
        Self::new(self.device.clone())
    }

    /// Submits an I/O request to the device.
    pub fn submit(
        self: &Arc<Self>,
        op: blk::Op,
        block: u64,
        offset: usize,
        len: usize,
        ctx: C,
    ) -> Result<(), ErrorCode>
    where
        C: Buffer,
    {
        if len == 0 {
            return Err(ErrorCode::InvalidArg);
        }

        if !is_aligned(offset, C::PAGE_SIZE) || !is_aligned(len, C::PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        if len > MAX_SEGMENTS * C::PAGE_SIZE {
            return Err(ErrorCode::InvalidArg);
        }

        if !is_aligned(len, self.device.block_size) {
            return Err(ErrorCode::NotAligned);
        }

        let num_blocks = (len / self.device.block_size) as u64;
        let Some(end) = block.checked_add(num_blocks) else {
            return Err(ErrorCode::OutOfBounds);
        };

        if end > self.device.num_blocks {
            return Err(ErrorCode::OutOfBounds);
        }

        // Build the segments.
        let first_page = offset / C::PAGE_SIZE;
        let end_page = first_page + len / C::PAGE_SIZE;
        let mut segments: ArrayVec<Segment, MAX_SEGMENTS> = ArrayVec::new();
        for index in first_page..end_page {
            let paddr = ctx.page_paddr(index)?;

            if let Some(last) = segments.as_slice_mut().last_mut() {
                let last_end = last.paddr + last.len;
                if last_end == paddr {
                    last.len += C::PAGE_SIZE;
                    continue;
                }
            }

            let segment = Segment {
                paddr,
                len: C::PAGE_SIZE,
            };

            if segments.try_push(segment).is_err() {
                return Err(ErrorCode::InvalidArg);
            }
        }

        let request = Request {
            blk: self.clone(),
            ctx,
            op,
            block,
            segments,
        };

        let Ok(request) = Box::try_new(request) else {
            return Err(ErrorCode::OutOfMemory);
        };

        // Consume an inflight slot.
        {
            let mut mutable = self.mutable.lock();
            if mutable.num_inflights >= self.device.max_inflights {
                // Too many inflight requests.
                return Err(ErrorCode::Full);
            }

            mutable.num_inflights += 1;
        }

        let submitted = self.device.submit(request);
        if let Err(err) = submitted {
            let mut mutable = self.mutable.lock();
            mutable.num_inflights -= 1;
            return Err(err);
        }

        Ok(())
    }

    /// Completes an I/O request.
    ///
    /// This method is called when the device driver has finished processing
    /// the request. `completion` is `Err` if the request has failed.
    pub(crate) fn complete(&self, ctx: C, completion: Result<(), ErrorCode>) {
        let mut mutable = self.mutable.lock();
        mutable.completed.push_back((ctx, completion));

        let Some(subscriber) = mutable.notifier.take() else {
            return;
        };

        let Some((ctx, _)) = mutable.completed.back() else {
            unreachable!();
        };

        let result = subscriber.notify(ctx);
        if let Err(err) = result {
            ftl_driver::warn!(self.device.env, "failed to notify a completion: {:?}", err);
            mutable.notifier = Some(subscriber);
        }
    }

    pub fn subscribe(&self, subscriber: N) -> Option<(C, Result<(), ErrorCode>)> {
        let mut mutable = self.mutable.lock();

        let Some(completion) = mutable.completed.pop_front() else {
            mutable.notifier = Some(subscriber);
            return None;
        };

        mutable.num_inflights -= 1;
        Some(completion)
    }
}
