use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_types::blk::COOKIE_MAX;
use ftl_types::blk::IO_ERROR_FLAG;
use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::arch::MIN_PAGE_SIZE;
use crate::driver::DRIVER_ENV;
use crate::handle::Handleable;
use crate::poll::Poll;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;
use crate::vmobject::VmObject;

pub const ROOT_BLK_LIMIT: usize = 64;
const MAX_LEN: usize = MAX_SEGMENTS * MIN_PAGE_SIZE;

pub type BlkDriver = Box<dyn blk::Driver>;

pub static GLOBAL_BLK: SpinLock<Option<Arc<BlkDevice>>> = SpinLock::new(None);

struct Request {
    blk: SharedRef<Blk>,
    _vmo: SharedRef<VmObject>,
    op: blk::Op,
    block: u64,
    segments: ArrayVec<Segment, MAX_SEGMENTS>,
    cookie: usize,
}

struct DeviceMutable {
    pending: VecDeque<Box<Request>>,
    inflight: Vec<Option<Box<Request>>>,
}

pub struct BlkDevice {
    driver: BlkDriver,
    irq: u8,
    block_size: usize,
    num_blocks: u64,
    mutable: SpinLock<DeviceMutable>,
}

impl BlkDevice {
    pub fn new(driver: BlkDriver, irq: u8) -> Result<Self, ErrorCode> {
        let mut inflight = Vec::new();
        inflight
            .try_reserve_exact(driver.max_inflight())
            .map_err(|_| ErrorCode::OutOfMemory)?;
        inflight.resize_with(driver.max_inflight(), || None);

        let block_size = driver.block_size();
        if block_size == 0 {
            return Err(ErrorCode::BadDevice);
        }

        let num_blocks = driver.num_blocks();
        Ok(Self {
            driver,
            irq,
            block_size,
            num_blocks,
            mutable: SpinLock::new(DeviceMutable {
                pending: VecDeque::new(),
                inflight,
            }),
        })
    }

    pub fn irq(&self) -> u8 {
        self.irq
    }

    fn submit(&self, request: Request) -> Result<(), ErrorCode> {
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

    fn flush_pending(&self, mutable: &mut DeviceMutable) {
        while let Some(request) = mutable.pending.front() {
            let driver_request = blk::Request {
                op: request.op,
                block: request.block,
                segments: request.segments.as_slice(),
            };

            let result = self.driver.try_submit(&DRIVER_ENV, &driver_request);
            if let Err(blk::Error::QueueFull) = result {
                break;
            }

            let Some(request) = mutable.pending.pop_front() else {
                break;
            };

            match result {
                Ok(slot) => {
                    let Some(entry) = mutable.inflight.get_mut(slot) else {
                        warn!("blk: driver returned an invalid slot {}", slot);
                        request.blk.complete(request.cookie, Err(ErrorCode::Io));
                        continue;
                    };

                    if entry.is_some() {
                        warn!("blk: driver returned an in-use slot {}", slot);
                        request.blk.complete(request.cookie, Err(ErrorCode::Io));
                        continue;
                    }

                    *entry = Some(request);
                }
                Err(err) => {
                    warn!("blk: failed to submit a request: {:?}", err);
                    request.blk.complete(request.cookie, Err(ErrorCode::Io));
                }
            }
        }
    }

    pub fn poll(&self, irq: Option<u8>) {
        if irq != Some(self.irq) {
            return;
        }

        self.driver.handle_interrupt(&DRIVER_ENV);

        let mut mutable = self.mutable.lock();
        while let Some((slot, result)) = self.driver.pop_completed(&DRIVER_ENV) {
            let Some(entry) = mutable.inflight.get_mut(slot) else {
                warn!("blk: unknown request slot {}", slot);
                continue;
            };

            let Some(request) = entry.take() else {
                warn!("blk: unknown request slot {}", slot);
                continue;
            };

            let completion = match result {
                Ok(()) => Ok(()),
                Err(err) => {
                    trace!("blk: I/O error at block {}: {:?}", request.block, err);
                    Err(ErrorCode::Io)
                }
            };

            request.blk.complete(request.cookie, completion);
        }

        self.flush_pending(&mut mutable);
    }
}

struct BlkMutable {
    inflights: usize,
    completed: VecDeque<(usize, Result<(), ErrorCode>)>,
    subscriber: Option<SharedRef<Poll>>,
}

pub struct Blk {
    device: Arc<BlkDevice>,
    limit: usize,
    mutable: SpinLock<BlkMutable>,
}

impl Blk {
    pub fn new(device: Arc<BlkDevice>, limit: usize) -> Result<Self, ErrorCode> {
        let mut completed = VecDeque::new();
        completed
            .try_reserve_exact(limit)
            .map_err(|_| ErrorCode::OutOfMemory)?;

        Ok(Self {
            device,
            limit,
            mutable: SpinLock::new(BlkMutable {
                inflights: 0,
                completed,
                subscriber: None,
            }),
        })
    }

    fn submit(
        self: &SharedRef<Self>,
        op: blk::Op,
        block: u64,
        vmo: SharedRef<VmObject>,
        offset: usize,
        len: usize,
        cookie: usize,
    ) -> Result<(), ErrorCode> {
        if cookie > COOKIE_MAX || len == 0 {
            return Err(ErrorCode::InvalidArg);
        }

        if !is_aligned(offset, MIN_PAGE_SIZE) || !is_aligned(len, self.device.block_size) {
            return Err(ErrorCode::NotAligned);
        }

        if !is_aligned(len, MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        if len > MAX_LEN {
            return Err(ErrorCode::InvalidArg);
        }

        let num_blocks = (len / self.device.block_size) as u64;
        let Some(end) = block.checked_add(num_blocks) else {
            return Err(ErrorCode::OutOfBounds);
        };

        if end > self.device.num_blocks {
            return Err(ErrorCode::OutOfBounds);
        }

        let first_page = offset / MIN_PAGE_SIZE;
        let num_pages = len / MIN_PAGE_SIZE;
        let end_page = first_page + num_pages;

        let mut segments: ArrayVec<Segment, MAX_SEGMENTS> = ArrayVec::new();
        for index in first_page..end_page {
            let paddr = vmo.ensure_page(index)?;
            let paddr = paddr.as_usize();

            if let Some(last) = segments.as_slice_mut().last_mut() {
                let last_end = last.paddr + last.len;
                if last_end == paddr {
                    last.len += MIN_PAGE_SIZE;
                    continue;
                }
            }

            let segment = Segment {
                paddr,
                len: MIN_PAGE_SIZE,
            };

            if segments.try_push(segment).is_err() {
                return Err(ErrorCode::InvalidArg);
            }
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
            _vmo: vmo,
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

    fn complete(&self, cookie: usize, completion: Result<(), ErrorCode>) {
        let subscriber = {
            let mut mutable = self.mutable.lock();
            mutable.completed.push_back((cookie, completion));
            mutable.subscriber.take()
        };

        if let Some(subscriber) = subscriber
            && let Err(err) = subscriber.notify(cookie)
        {
            warn!("blk: failed to notify a completion: {:?}", err);
        }
    }

    fn subscribe(&self, subscriber: SharedRef<Poll>) -> Option<(usize, Result<(), ErrorCode>)> {
        let mut mutable = self.mutable.lock();

        let Some(completion) = mutable.completed.pop_front() else {
            mutable.subscriber = Some(subscriber);
            return None;
        };

        mutable.inflights -= 1;
        Some(completion)
    }
}

impl Handleable for Blk {}

pub fn sys_blk_read(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let blk_id = HandleId::new(ctx.a0);
    let block = ctx.a1 as u64;
    let vmo_id = HandleId::new(ctx.a2);
    let offset = ctx.a3;
    let len = ctx.a4;
    let cookie = ctx.a5;

    let (blk_handle, vmo_handle) = current.hspace().get2::<Blk, VmObject>(blk_id, vmo_id)?;
    let blk = blk_handle.authorize(HandleRight::READ)?;
    let vmo = vmo_handle.authorize(HandleRight::WRITE)?;
    blk.submit(blk::Op::Read, block, vmo, offset, len, cookie)?;
    Ok(SyscallOutput::Done(0))
}

pub fn sys_blk_write(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let blk_id = HandleId::new(ctx.a0);
    let block = ctx.a1 as u64;
    let vmo_id = HandleId::new(ctx.a2);
    let offset = ctx.a3;
    let len = ctx.a4;
    let cookie = ctx.a5;

    let (blk_handle, vmo_handle) = current.hspace().get2::<Blk, VmObject>(blk_id, vmo_id)?;
    let blk = blk_handle.authorize(HandleRight::WRITE)?;
    let vmo = vmo_handle.authorize(HandleRight::READ)?;
    blk.submit(blk::Op::Write, block, vmo, offset, len, cookie)?;
    Ok(SyscallOutput::Done(0))
}

pub fn sys_blk_subscribe(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let blk_id = HandleId::new(ctx.a0);
    let poll_id = HandleId::new(ctx.a1);

    let (blk_handle, poll_handle) = current.hspace().get2::<Blk, Poll>(blk_id, poll_id)?;
    let blk = blk_handle.authorize(HandleRight::READ)?;
    let poll = poll_handle.authorize(HandleRight::WRITE)?;

    let Some((cookie, completion)) = blk.subscribe(poll) else {
        return Err(ErrorCode::Empty);
    };

    let retval = match completion {
        Ok(()) => cookie,
        Err(_) => cookie | IO_ERROR_FLAG,
    };

    Ok(SyscallOutput::Done(retval))
}
