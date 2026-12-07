use alloc::boxed::Box;
use alloc::sync::Arc;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_driver::env::Env;
use ftl_types::error::ErrorCode;
use ftl_utils::spinlock::SpinLock;

use crate::blk::Blk;
use crate::blk::Notify;
use crate::slot::Slot;
use crate::slot::SlotTable;

/// An I/O request to the device.
pub(crate) struct Request<N, C> {
    pub(crate) blk: Arc<Blk<N, C>>,
    pub(crate) ctx: C,
    pub(crate) op: blk::Op,
    pub(crate) block: u64,
    pub(crate) segments: ArrayVec<Segment, MAX_SEGMENTS>,
}

pub struct Device<N, C> {
    pub(crate) env: &'static dyn Env,
    driver: Box<dyn blk::Driver<Token = Slot>>,
    irq: u8,
    pub(crate) max_inflight: usize,
    pub(crate) block_size: usize,
    pub(crate) num_blocks: u64,
    inflights: SpinLock<SlotTable<Box<Request<N, C>>>>,
}

impl<N: Notify<C>, C> Device<N, C> {
    pub fn new(
        env: &'static dyn Env,
        driver: Box<dyn blk::Driver<Token = Slot>>,
        irq: u8,
    ) -> Result<Self, ErrorCode> {
        let max_inflight = driver.max_inflight();
        let inflights = SlotTable::new(max_inflight)?;

        let block_size = driver.block_size();
        if !block_size.is_power_of_two() {
            return Err(ErrorCode::BadDevice);
        }

        let num_blocks = driver.num_blocks();
        Ok(Self {
            env,
            driver,
            irq,
            max_inflight,
            block_size,
            num_blocks,
            inflights: SpinLock::new(inflights),
        })
    }

    pub fn irq(&self) -> u8 {
        self.irq
    }

    pub(crate) fn submit(&self, request: Box<Request<N, C>>) {
        let mut inflights = self.inflights.lock();
        let (slot, request) = match inflights.insert(request) {
            Ok(inserted) => inserted,
            Err(request) => {
                ftl_driver::warn!(self.env, "no free inflight slot");
                request.blk.complete(request.ctx, Err(ErrorCode::Io));
                return;
            }
        };

        let driver_request = blk::Request {
            op: request.op,
            block: request.block,
            segments: request.segments.as_slice(),
        };

        let result = self.driver.try_submit(self.env, slot, &driver_request);
        let Err((slot, err)) = result else {
            return;
        };

        let Some(request) = inflights.remove(slot) else {
            ftl_driver::warn!(self.env, "driver returned an unknown slot");
            return;
        };

        ftl_driver::warn!(self.env, "failed to submit a request: {:?}", err);
        request.blk.complete(request.ctx, Err(ErrorCode::Io));
    }

    pub fn poll(&self, irq: Option<u8>) {
        if irq != Some(self.irq) {
            return;
        }

        self.driver.handle_interrupt(self.env);

        let mut inflights = self.inflights.lock();
        while let Some((slot, result)) = self.driver.poll(self.env) {
            let Some(request) = inflights.remove(slot) else {
                ftl_driver::warn!(self.env, "driver completed an unknown slot");
                continue;
            };

            let completion = match result {
                Ok(()) => Ok(()),
                Err(err) => {
                    ftl_driver::trace!(self.env, "I/O error at block {}: {:?}", request.block, err);
                    Err(ErrorCode::Io)
                }
            };

            request.blk.complete(request.ctx, completion);
        }
    }
}
