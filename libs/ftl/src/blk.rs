use core::mem::MaybeUninit;

use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::syscall::Syscall;

use crate::arch::syscall3;
use crate::arch::syscall6;
use crate::handle::OwnedHandle;
use crate::poll::Poll;
use crate::vmo::Vmo;

pub struct Completion {
    pub cookie: usize,
    pub result: Result<(), ErrorCode>,
}

pub struct Blk {
    handle: OwnedHandle,
}

impl Blk {
    pub unsafe fn from_handle(id: HandleId) -> Self {
        let handle = OwnedHandle::new(id);
        Self { handle }
    }

    pub fn into_handle(self) -> OwnedHandle {
        self.handle
    }

    pub fn id(&self) -> HandleId {
        self.handle.id()
    }

    pub fn duplicate(&self, rights: HandleRight) -> Result<Self, ErrorCode> {
        let handle = self.handle.duplicate(rights)?;
        Ok(Self { handle })
    }

    pub fn read(
        &self,
        block: u64,
        vmo: &Vmo,
        offset: usize,
        len: usize,
        cookie: usize,
    ) -> Result<(), ErrorCode> {
        syscall6(
            Syscall::BlkRead,
            self.handle.id().as_usize(),
            block as usize,
            vmo.handle().id().as_usize(),
            offset,
            len,
            cookie,
        )?;
        Ok(())
    }

    pub fn write(
        &self,
        block: u64,
        vmo: &Vmo,
        offset: usize,
        len: usize,
        cookie: usize,
    ) -> Result<(), ErrorCode> {
        syscall6(
            Syscall::BlkWrite,
            self.handle.id().as_usize(),
            block as usize,
            vmo.handle().id().as_usize(),
            offset,
            len,
            cookie,
        )?;
        Ok(())
    }

    pub fn subscribe(&self, poll: &Poll) -> Result<Completion, ErrorCode> {
        let mut raw = MaybeUninit::<ftl_types::blk::Completion>::uninit();
        syscall3(
            Syscall::BlkSubscribe,
            self.handle.id().as_usize(),
            poll.handle().id().as_usize(),
            raw.as_mut_ptr() as usize,
        )?;

        let raw = unsafe { raw.assume_init() };
        let result = if raw.result == 0 {
            Ok(())
        } else {
            Err(ErrorCode::from_usize(raw.result as usize))
        };

        Ok(Completion {
            cookie: raw.cookie,
            result,
        })
    }
}
