use alloc::collections::VecDeque;
use alloc::sync::Arc;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_types::error::ErrorCode;
use ftl_types::syscall::SysRetVal;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::device::Device;
use crate::device::Request;

pub trait Notify: Send + 'static {
    fn notify(&self, cookie: usize) -> Result<(), ErrorCode>;
}

struct Mutable<N> {
    inflights: usize,
    completed: VecDeque<(usize, Result<(), ErrorCode>)>,
    subscriber: Option<N>,
}

pub struct Blk<N: Notify, P: Send + 'static> {
    device: Arc<Device<N, P>>,
    limit: usize,
    mutable: SpinLock<Mutable<N>>,
}

impl<N: Notify, P: Send + 'static> Blk<N, P> {
    pub fn new(device: Arc<Device<N, P>>, limit: usize) -> Result<Self, ErrorCode> {
        let mut completed = VecDeque::new();
        completed
            .try_reserve_exact(limit)
            .map_err(|_| ErrorCode::OutOfMemory)?;

        Ok(Self {
            device,
            limit,
            mutable: SpinLock::new(Mutable {
                inflights: 0,
                completed,
                subscriber: None,
            }),
        })
    }

    pub fn submit(
        self: &Arc<Self>,
        op: blk::Op,
        block: u64,
        len: usize,
        segments: ArrayVec<Segment, MAX_SEGMENTS>,
        pin: P,
        cookie: usize,
    ) -> Result<(), ErrorCode> {
        if cookie > SysRetVal::VALUE_MAX || len == 0 {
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

        {
            let mut mutable = self.mutable.lock();
            if mutable.inflights >= self.limit {
                return Err(ErrorCode::Busy);
            }

            mutable.inflights += 1;
        }

        let request = Request {
            blk: self.clone(),
            _pin: pin,
            op,
            block,
            segments,
            cookie,
        };

        if let Err(err) = self.device.submit(request) {
            self.mutable.lock().inflights -= 1;
            return Err(err);
        }

        Ok(())
    }

    pub(crate) fn complete(&self, cookie: usize, completion: Result<(), ErrorCode>) {
        let subscriber = {
            let mut mutable = self.mutable.lock();
            mutable.completed.push_back((cookie, completion));
            mutable.subscriber.take()
        };

        let Some(subscriber) = subscriber else {
            return;
        };

        if let Err(err) = subscriber.notify(cookie) {
            ftl_driver::warn!(self.device.env, "failed to notify a completion: {:?}", err);
            let mut mutable = self.mutable.lock();
            if mutable.subscriber.is_none() {
                mutable.subscriber = Some(subscriber);
            }
        }
    }

    pub fn subscribe(&self, subscriber: N) -> Option<(usize, Result<(), ErrorCode>)> {
        let mut mutable = self.mutable.lock();

        let Some(completion) = mutable.completed.pop_front() else {
            mutable.subscriber = Some(subscriber);
            return None;
        };

        mutable.inflights -= 1;
        Some(completion)
    }
}
