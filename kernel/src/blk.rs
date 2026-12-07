use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::sync::Weak;

use ftl_arrayvec::ArrayMap;
use ftl_arrayvec::ArrayVec;
use ftl_driver::blk;
use ftl_driver::blk::MAX_SEGMENTS;
use ftl_driver::blk::Segment;
use ftl_types::blk::Completion;
use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::address::UAddr;
use crate::address::USlice;
use crate::arch;
use crate::arch::MIN_PAGE_SIZE;
use crate::driver::DRIVER_ENV;
use crate::handle::Handleable;
use crate::poll::Poll;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;
use crate::vmobject::VmObject;

const MAX_LEN: usize = MAX_SEGMENTS * MIN_PAGE_SIZE;
const MAX_DEVICES: usize = 2;

type Driver = Box<dyn blk::Driver<Token = ftl_blkmux::Slot>>;
type Device = ftl_blkmux::Device<SharedRef<Poll>, Ctx>;

static BLK_DEVICE_PROBERS: &[fn(&ftl_driver::device::Device) -> Option<Driver>] = &[];
static DEVICES: SpinLock<ArrayMap<u8, Weak<Device>, MAX_DEVICES>> = SpinLock::new(ArrayMap::new());

struct Ctx {
    _vmo: SharedRef<VmObject>,
    cookie: usize,
}

impl ftl_blkmux::Notify<Ctx> for SharedRef<Poll> {
    fn notify(&self, ctx: &Ctx) -> Result<(), ErrorCode> {
        Poll::notify(self, ctx.cookie)
    }
}

pub struct Blk {
    inner: Arc<ftl_blkmux::Blk<SharedRef<Poll>, Ctx>>,
}

impl Blk {
    fn new(device: Arc<Device>) -> Result<Self, ErrorCode> {
        let inner = ftl_blkmux::Blk::new(device)?;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    fn submit(
        &self,
        op: blk::Op,
        block: u64,
        vmo: SharedRef<VmObject>,
        offset: usize,
        len: usize,
        cookie: usize,
    ) -> Result<(), ErrorCode> {
        if cookie > (isize::MAX as usize) {
            return Err(ErrorCode::InvalidArg);
        }

        if !is_aligned(offset, MIN_PAGE_SIZE) || !is_aligned(len, MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        if len > MAX_LEN {
            return Err(ErrorCode::InvalidArg);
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

        let ctx = Ctx { _vmo: vmo, cookie };
        self.inner.submit(op, block, len, segments, ctx)
    }

    fn subscribe(&self, poll: SharedRef<Poll>) -> Result<Completion, ErrorCode> {
        let Some((ctx, result)) = self.inner.subscribe(poll) else {
            return Err(ErrorCode::Empty);
        };

        let result = match result {
            Ok(()) => 0,
            Err(err) => err as isize,
        };

        Ok(Completion {
            cookie: ctx.cookie,
            result,
        })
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
    let out = USlice::new(UAddr::new(ctx.a2), size_of::<Completion>())?;

    let (blk_handle, poll_handle) = current.hspace().get2::<Blk, Poll>(blk_id, poll_id)?;
    let blk = blk_handle.authorize(HandleRight::READ)?;
    let poll = poll_handle.authorize(HandleRight::WRITE)?;

    let completion = blk.subscribe(poll)?;
    out.write(completion)?;
    Ok(SyscallOutput::Done(0))
}

fn init_blk_driver(driver: Driver, irq: u8) -> Option<Blk> {
    let device = match Device::new(&DRIVER_ENV, driver) {
        Ok(device) => Arc::new(device),
        Err(err) => {
            warn!("failed to initialize a block device: {:?}", err);
            return None;
        }
    };

    let blk = match Blk::new(device.clone()) {
        Ok(blk) => blk,
        Err(err) => {
            warn!("failed to create a blk: {:?}", err);
            return None;
        }
    };

    {
        let mut devices = DEVICES.lock();
        if devices.contains_key(&irq) {
            warn!("IRQ {} is already used by another block device", irq);
            return None;
        }

        if devices.try_insert(irq, Arc::downgrade(&device)).is_err() {
            warn!("too many block devices, ignoring");
            return None;
        }
    }

    arch::interrupt_acquire(irq).expect("failed to enable blk IRQ");
    Some(blk)
}

pub fn probe(device: &ftl_driver::device::Device) -> Option<Blk> {
    for probe in BLK_DEVICE_PROBERS {
        if let Some(driver) = probe(device) {
            return init_blk_driver(driver, device.irq);
        }
    }

    None
}

pub fn handle_irq(irq: u8) {
    let device = {
        let devices = DEVICES.lock();
        let Some(weak) = devices.get(&irq) else {
            return;
        };

        weak.upgrade()
    };

    if let Some(device) = device {
        device.poll();
    }
}
