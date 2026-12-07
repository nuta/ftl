use alloc::boxed::Box;
use alloc::collections::VecDeque;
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

pub(crate) struct Request<N: Notify, P: Send + 'static> {
    pub(crate) blk: Arc<Blk<N, P>>,
    pub(crate) _pin: P,
    pub(crate) op: blk::Op,
    pub(crate) block: u64,
    pub(crate) segments: ArrayVec<Segment, MAX_SEGMENTS>,
    pub(crate) cookie: usize,
}

struct Mutable<N: Notify, P: Send + 'static> {
    pending: VecDeque<Box<Request<N, P>>>,
    inflight: SlotTable<Box<Request<N, P>>>,
}

pub struct Device<N: Notify, P: Send + 'static> {
    pub(crate) env: &'static dyn Env,
    driver: Box<dyn blk::Driver<Token = Slot>>,
    irq: u8,
    pub(crate) max_inflight: usize,
    pub(crate) block_size: usize,
    pub(crate) num_blocks: u64,
    mutable: SpinLock<Mutable<N, P>>,
}

impl<N: Notify, P: Send + 'static> Device<N, P> {
    pub fn new(
        env: &'static dyn Env,
        driver: Box<dyn blk::Driver<Token = Slot>>,
        irq: u8,
    ) -> Result<Self, ErrorCode> {
        let max_inflight = driver.max_inflight();
        let inflight = SlotTable::new(max_inflight)?;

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
            mutable: SpinLock::new(Mutable {
                pending: VecDeque::new(),
                inflight,
            }),
        })
    }

    pub fn irq(&self) -> u8 {
        self.irq
    }

    pub(crate) fn submit(&self, request: Request<N, P>) -> Result<(), ErrorCode> {
        let request = Box::try_new(request).map_err(|_| ErrorCode::OutOfMemory)?;
        let mut mutable = self.mutable.lock();
        mutable
            .pending
            .try_reserve(1)
            .map_err(|_| ErrorCode::OutOfMemory)?;

        mutable.pending.push_back(request);
        self.flush_pending(&mut mutable);
        Ok(())
    }

    fn flush_pending(&self, mutable: &mut Mutable<N, P>) {
        while let Some(request) = mutable.pending.pop_front() {
            let (slot, request) = match mutable.inflight.insert(request) {
                Ok(inserted) => inserted,
                Err(request) => {
                    mutable.pending.push_front(request);
                    break;
                }
            };

            let driver_request = blk::Request {
                op: request.op,
                block: request.block,
                segments: request.segments.as_slice(),
            };

            let result = self.driver.try_submit(self.env, slot, &driver_request);
            let Err((slot, err)) = result else {
                continue;
            };

            let Some(request) = mutable.inflight.remove(slot) else {
                ftl_driver::warn!(self.env, "driver returned an unknown slot");
                continue;
            };

            if err == blk::Error::QueueFull && !mutable.inflight.is_empty() {
                mutable.pending.push_front(request);
                break;
            }

            ftl_driver::warn!(self.env, "failed to submit a request: {:?}", err);
            request.blk.complete(request.cookie, Err(ErrorCode::Io));
        }
    }

    pub fn poll(&self, irq: Option<u8>) {
        if irq != Some(self.irq) {
            return;
        }

        self.driver.handle_interrupt(self.env);

        let mut mutable = self.mutable.lock();
        while let Some((slot, result)) = self.driver.poll(self.env) {
            let Some(request) = mutable.inflight.remove(slot) else {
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

            request.blk.complete(request.cookie, completion);
        }

        self.flush_pending(&mut mutable);
    }
}
