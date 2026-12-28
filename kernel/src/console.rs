use alloc::collections::VecDeque;
use core::cmp::min;
use core::mem::MaybeUninit;

use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_utils::reserve_slot::ReserveSlot;
use ftl_utils::ring_buffer::RingBuffer;
use ftl_utils::spinlock::SpinLock;

use crate::address::UAddr;
use crate::address::USlice;
use crate::handle::Handleable;
use crate::poll::EventEmitter;
use crate::poll::Poll;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;

const MAX_WRITE_LEN: usize = 512;

static DEVICE: SpinLock<Device> = SpinLock::new(Device::new());

struct Subscription {
    emitter: EventEmitter,
}

struct Device {
    buf: RingBuffer<u8, 256>,
    subscriptions: VecDeque<Subscription>,
}

impl Device {
    const fn new() -> Self {
        Self {
            buf: RingBuffer::new(),
            subscriptions: VecDeque::new(),
        }
    }

    fn drain_from_device(&mut self) {
        let mut tmp = [0u8; 16];
        loop {
            let n = crate::arch::console_read(&mut tmp);
            if n == 0 {
                break;
            }

            for &byte in &tmp[..n] {
                let _ = self.buf.try_push(byte);
            }
        }
    }

    fn read(&mut self, uslice: USlice) -> Result<usize, ErrorCode> {
        let mut n = 0;
        let (front, back) = self.buf.as_slices();
        for chunk in [front, back] {
            let len = min(chunk.len(), uslice.len() - n);
            if len == 0 {
                break;
            }

            uslice.subslice(n, len)?.write_bytes(&chunk[..len])?;
            n += len;
        }

        self.buf.consume(n);
        Ok(n)
    }

    fn take_subscriptions(&mut self) -> VecDeque<Subscription> {
        core::mem::take(&mut self.subscriptions)
    }
}

pub struct Console {
    _private: (),
}

impl Console {
    pub fn new() -> Self {
        Self { _private: () }
    }
}

impl Handleable for Console {}

pub fn handle_interrupt() {
    let subscriptions = {
        let mut device = DEVICE.lock();
        device.drain_from_device();
        device.take_subscriptions()
    };

    for subscription in subscriptions {
        let _ = subscription.emitter.emit();
    }
}

pub fn sys_console_write(
    _current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let len = min(ctx.a1, MAX_WRITE_LEN);
    if len == 0 {
        return Ok(SyscallOutput::Done(0));
    }

    let mut buf = [MaybeUninit::<u8>::uninit(); MAX_WRITE_LEN];

    let slice = USlice::new(UAddr::new(ctx.a0), len)?;
    let filled = slice.read_bytes_uninit(&mut buf[..len])?;
    let _guard = crate::print::PRINT_LOCK.lock();
    crate::arch::console_write(filled);

    Ok(SyscallOutput::Done(len))
}

pub fn sys_console_read(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let id = HandleId::new(ctx.a0);
    let uslice = USlice::new(UAddr::new(ctx.a1), ctx.a2)?;

    let console_handle = current.hspace().get::<Console>(id)?;
    let _console = console_handle.authorize(HandleRight::READ)?;

    let mut device = DEVICE.lock();
    let n = device.read(uslice)?;
    Ok(SyscallOutput::Done(n))
}

pub fn sys_console_subscribe(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let console_id = HandleId::new(ctx.a0);
    let poll_id = HandleId::new(ctx.a1);
    let cookie = ctx.a2;

    let (console_handle, poll_handle) = current
        .hspace()
        .get2::<Console, Poll>(console_id, poll_id)?;
    let _console = console_handle.authorize(HandleRight::READ)?;
    let poll = poll_handle.authorize(HandleRight::WRITE)?;

    let emitter = EventEmitter::new(poll, cookie)?;
    let mut device = DEVICE.lock();

    // Notify immediately if there is data to read.
    if !device.buf.is_empty() {
        drop(device);
        emitter.emit()?;
        return Ok(SyscallOutput::Done(0));
    }

    let slot = device
        .subscriptions
        .reserve_slot()
        .map_err(|_| ErrorCode::OutOfMemory)?;

    slot.push_back(Subscription { emitter });

    Ok(SyscallOutput::Done(0))
}
