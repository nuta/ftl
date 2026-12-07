use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_driver::env::Env;
use ftl_driver::trace;
use ftl_driver::warn;
use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use crate::blk::Blk;
use crate::blk::Notify;
use crate::slot::Slot;
use crate::slot::SlotTable;

/// An I/O request to the device.
pub(crate) struct Request<N, C> {
    pub blk: Arc<Blk<N, C>>,
    pub ctx: C,
    pub op: blk::Op,
    pub block: u64,
    pub segments: ArrayVec<Segment, MAX_SEGMENTS>,
}

struct Mutable<N, C> {
    inflights: SlotTable<Box<Request<N, C>>>,
    pending: VecDeque<Box<Request<N, C>>>,
}

pub struct Device<N, C> {
    pub(crate) env: &'static dyn Env,
    driver: Box<dyn blk::Driver<Token = Slot>>,
    pub(crate) max_inflights: usize,
    pub(crate) block_size: usize,
    pub(crate) num_blocks: u64,
    /// Requests being processed by the device. `Request` is boxed since it is
    /// large.
    mutable: SpinLock<Mutable<N, C>>,
}

impl<N: Notify<C>, C> Device<N, C> {
    pub fn new(
        env: &'static dyn Env,
        driver: Box<dyn blk::Driver<Token = Slot>>,
    ) -> Result<Self, ErrorCode> {
        let max_inflights = driver.max_inflights();
        let inflights = SlotTable::new(max_inflights)?;

        let mut pending = VecDeque::new();
        if pending.try_reserve_exact(max_inflights).is_err() {
            return Err(ErrorCode::OutOfMemory);
        }

        let block_size = driver.block_size();
        if !block_size.is_power_of_two() {
            return Err(ErrorCode::BadDevice);
        }

        let num_blocks = driver.num_blocks();
        Ok(Self {
            env,
            driver,
            max_inflights,
            block_size,
            num_blocks,
            mutable: SpinLock::new(Mutable { inflights, pending }),
        })
    }

    pub(crate) fn submit(&self, request: Box<Request<N, C>>) -> Result<(), ErrorCode> {
        let mut mutable = self.mutable.lock();
        let sent = self.try_send(&mut mutable.inflights, request);
        let request = match sent {
            Ok(()) => return Ok(()),
            Err(request) => request,
        };

        if mutable.pending.len() >= self.max_inflights {
            // Too many pending requests.
            return Err(ErrorCode::Full);
        }

        // Enqueue the request to the pending queue.
        mutable.pending.push_back(request);
        Ok(())
    }

    fn try_send(
        &self,
        inflights: &mut SlotTable<Box<Request<N, C>>>,
        request: Box<Request<N, C>>,
    ) -> Result<(), Box<Request<N, C>>> {
        let (slot, request) = match inflights.insert(request) {
            Ok(inserted) => inserted,
            Err(request) => return Err(request),
        };

        let req = blk::Request {
            op: request.op,
            block: request.block,
            segments: request.segments.as_slice(),
        };

        // Try to submit the request to the device.
        match self.driver.try_submit(self.env, slot, &req) {
            Ok(()) => (),
            Err(slot) => {
                // The device queue is full.
                let Some(request) = inflights.remove(slot) else {
                    unreachable!();
                };

                return Err(request);
            }
        }

        Ok(())
    }

    pub fn poll(&self) {
        self.driver.handle_interrupt(self.env);

        let mut mutable = self.mutable.lock();

        // Pop completed requests from the device.
        while let Some((slot, result)) = self.driver.poll(self.env) {
            let Some(request) = mutable.inflights.remove(slot) else {
                warn!(self.env, "driver completed an unknown slot");
                continue;
            };

            let completion = match result {
                Ok(()) => Ok(()),
                Err(err) => {
                    trace!(self.env, "I/O error at block {}: {:?}", request.block, err);
                    Err(ErrorCode::Io)
                }
            };

            request.blk.complete(request.ctx, completion);
        }

        // Send pending requests to the device.
        while let Some(request) = mutable.pending.pop_front() {
            if let Err(request) = self.try_send(&mut mutable.inflights, request) {
                // The device queue is full.
                mutable.pending.push_front(request);
                break;
            }
        }
    }
}
