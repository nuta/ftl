use ftl_types::blk::IO_ERROR_FLAG;
use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::syscall::Syscall;

use crate::arch::syscall2;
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
        let retval = syscall2(
            Syscall::BlkSubscribe,
            self.handle.id().as_usize(),
            poll.handle().id().as_usize(),
        )?;

        let cookie = retval & !IO_ERROR_FLAG;
        let result = if retval & IO_ERROR_FLAG != 0 {
            Err(ErrorCode::Io)
        } else {
            Ok(())
        };

        Ok(Completion { cookie, result })
    }
}
