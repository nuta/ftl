use alloc::boxed::Box;
use alloc::sync::Arc;

use ftl_arrayvec::ArrayMap;
use ftl_driver::blk;
use ftl_types::blk::Completion;
use ftl_types::blk::Info;
use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_utils::spinlock::SpinLock;

use crate::address::UAddr;
use crate::address::USlice;
use crate::arch;
use crate::arch::MIN_PAGE_SIZE;
use crate::driver::DRIVER_ENV;
use crate::handle::Handle;
use crate::handle::Handleable;
use crate::poll::Poll;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;
use crate::vmobject::VmObject;

const MAX_DEVICES: usize = 2;

type Driver = Box<dyn blk::Driver<Token = ftl_blkmux::Slot>>;
type Device = ftl_blkmux::Device<SharedRef<Poll>, Ctx>;

static BLK_DEVICE_PROBERS: &[fn(&ftl_driver::device::Device) -> Option<Driver>] = &[
    #[cfg(feature = "virtio_blk")]
    probe_blk_driver::<virtio_blk::VirtioBlk<ftl_blkmux::Slot>>,
    #[cfg(feature = "virtio_scsi")]
    probe_blk_driver::<virtio_scsi::VirtioScsi<ftl_blkmux::Slot>>,
];
static DEVICES: SpinLock<ArrayMap<u8, Arc<Device>, MAX_DEVICES>> = SpinLock::new(ArrayMap::new());

struct Ctx {
    vmo: SharedRef<VmObject>,
    cookie: usize,
}

impl ftl_blkmux::Buffer for Ctx {
    const PAGE_SIZE: usize = MIN_PAGE_SIZE;

    fn page_paddr(&self, index: usize) -> Result<usize, ErrorCode> {
        let paddr = self.vmo.ensure_page(index)?;
        Ok(paddr.as_usize())
    }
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
        let Ok(inner) = Arc::try_new(inner) else {
            return Err(ErrorCode::OutOfMemory);
        };

        Ok(Self { inner })
    }

    fn share(&self) -> Result<Self, ErrorCode> {
        let inner = self.inner.share()?;
        let Ok(inner) = Arc::try_new(inner) else {
            return Err(ErrorCode::OutOfMemory);
        };

        Ok(Self { inner })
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

        let ctx = Ctx { vmo, cookie };
        self.inner.submit(op, block, offset, len, ctx)
    }

    fn info(&self) -> Info {
        Info {
            num_blocks: self.inner.num_blocks(),
            block_size: self.inner.block_size(),
        }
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

impl Handleable for Blk {
    fn is_duplicatable(&self) -> bool {
        false
    }
}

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

pub fn sys_blk_share(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let blk_id = HandleId::new(ctx.a0);
    let rights = HandleRight::from_raw(ctx.a1)?;

    let blk_handle = current.hspace().get::<Blk>(blk_id)?;
    if !blk_handle.rights().contains(rights) {
        return Err(ErrorCode::NotAllowed);
    }

    let blk = blk_handle.object().share()?;
    let handle = Handle::new(SharedRef::new(blk)?, rights);
    let id = current.hspace().insert(handle)?;
    Ok(SyscallOutput::Done(id.as_usize()))
}

pub fn sys_blk_info(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let blk_id = HandleId::new(ctx.a0);
    let out = USlice::new(UAddr::new(ctx.a1), size_of::<Info>())?;

    let blk_handle = current.hspace().get::<Blk>(blk_id)?;
    let rights = blk_handle.rights();
    if !rights.contains(HandleRight::READ) && !rights.contains(HandleRight::WRITE) {
        return Err(ErrorCode::NotAllowed);
    }

    out.write(blk_handle.object().info())?;
    Ok(SyscallOutput::Done(0))
}

fn probe_blk_driver<D>(device: &ftl_driver::device::Device) -> Option<Driver>
where
    D: blk::Driver<Token = ftl_blkmux::Slot> + 'static,
{
    let driver = D::probe(&DRIVER_ENV, device)?;
    Some(Box::new(driver))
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

        if devices.try_insert(irq, device.clone()).is_err() {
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
        let Some(device) = devices.get(&irq) else {
            return;
        };

        device.clone()
    };

    device.poll();
}
