use alloc::vec::Vec;
use core::cmp::min;
use core::mem;

use ftl_types::error::ErrorCode;
use ftl_types::handle::HANDLE_ID_MAX;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_utils::fxhash::FxHashMap;
use ftl_utils::reserve_slot::ReserveSlot;
use ftl_utils::spinlock::SpinLock;
use ftl_utils::static_assert;

use crate::handle::AnyHandle;
use crate::handle::Handle;
use crate::handle::Handleable;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;

const NUM_HANDLES_MAX: usize = 8192;
const MAX_DEPTH: usize = 4;

static_assert!(NUM_HANDLES_MAX <= HANDLE_ID_MAX);

struct Mutable {
    destroyed: bool,
    threads: Vec<SharedRef<Thread>>,
    handles: FxHashMap<usize, AnyHandle>,
    allocate_id_from: usize,
}

/// A handle space.
pub struct HandleSpace {
    depth: usize,
    mutable: SpinLock<Mutable>,
}

impl HandleSpace {
    pub fn new(depth: usize) -> Self {
        Self {
            depth,
            mutable: SpinLock::new(Mutable {
                destroyed: false,
                threads: Vec::new(),
                handles: FxHashMap::new(),
                allocate_id_from: 1,
            }),
        }
    }

    pub fn add_thread(&self, thread: SharedRef<Thread>) -> Result<(), ErrorCode> {
        let mut mutable = self.mutable.lock();
        if mutable.destroyed {
            return Err(ErrorCode::Destroyed);
        }

        let slot = mutable
            .threads
            .reserve_slot()
            .map_err(|_| ErrorCode::OutOfMemory)?;

        slot.push(thread);
        Ok(())
    }

    pub fn remove_thread(&self, thread: &Thread) {
        self.mutable
            .lock()
            .threads
            .retain(|t| !core::ptr::eq(t.as_ptr(), thread));
    }

    pub fn insert<H: Into<AnyHandle>>(&self, handle: H) -> Result<HandleId, ErrorCode> {
        let mut mutable = self.mutable.lock();
        let id = Self::find_free_id(&mutable)?;
        self.do_insert(&mut mutable, id, handle.into())?;
        Ok(id)
    }

    /// Moves a handle to another handle space.
    pub fn do_move(
        &self,
        id: HandleId,
        dst: &HandleSpace,
        rights: HandleRight,
    ) -> Result<HandleId, ErrorCode> {
        if core::ptr::eq(self, dst) {
            // The same handle space.
            return Err(ErrorCode::InvalidArg);
        }

        let (mut src_mutable, mut dst_mutable) = SpinLock::lock_two(&self.mutable, &dst.mutable);

        let handle = src_mutable
            .handles
            .get(&id.as_usize())
            .cloned()
            .ok_or(ErrorCode::HandleNotFound)?;

        if handle.is::<HandleSpace>() {
            // Moving a hspace is not allowed because it can create a cycle.
            return Err(ErrorCode::NotAllowed);
        }

        let handle = handle.update_rights(rights)?;

        let new_id = Self::find_free_id(&dst_mutable)?;
        dst.do_insert(&mut dst_mutable, new_id, handle)?;
        src_mutable.handles.remove(&id.as_usize());
        src_mutable.allocate_id_from = min(src_mutable.allocate_id_from, id.as_usize());
        Ok(new_id)
    }

    pub fn duplicate(&self, id: HandleId, rights: HandleRight) -> Result<HandleId, ErrorCode> {
        let mut mutable = self.mutable.lock();
        let handle = mutable
            .handles
            .get(&id.as_usize())
            .cloned()
            .ok_or(ErrorCode::HandleNotFound)?;

        if !handle.is_duplicatable() {
            return Err(ErrorCode::NotAllowed);
        }

        let handle = handle.update_rights(rights)?;

        let new_id = Self::find_free_id(&mutable)?;
        self.do_insert(&mut mutable, new_id, handle)?;
        Ok(new_id)
    }

    fn find_free_id(mutable: &Mutable) -> Result<HandleId, ErrorCode> {
        for raw_id in mutable.allocate_id_from..=NUM_HANDLES_MAX {
            if !mutable.handles.contains_key(&raw_id) {
                return Ok(HandleId::new(raw_id));
            }
        }

        Err(ErrorCode::TooManyHandles)
    }

    pub fn insert_at<H: Into<AnyHandle>>(&self, id: HandleId, handle: H) -> Result<(), ErrorCode> {
        let mut mutable = self.mutable.lock();
        self.do_insert(&mut mutable, id, handle.into())
    }

    fn do_insert(
        &self,
        mutable: &mut Mutable,
        id: HandleId,
        handle: AnyHandle,
    ) -> Result<(), ErrorCode> {
        if mutable.destroyed {
            return Err(ErrorCode::Destroyed);
        }

        let raw_id = id.as_usize();
        if raw_id == 0 || raw_id > NUM_HANDLES_MAX {
            return Err(ErrorCode::InvalidHandleId);
        }

        if mutable.handles.contains_key(&raw_id) {
            return Err(ErrorCode::AlreadyExists);
        }

        mutable
            .handles
            .reserve_slot()
            .map_err(|_| ErrorCode::OutOfMemory)?
            .insert(raw_id, handle);

        if raw_id == mutable.allocate_id_from {
            mutable.allocate_id_from = raw_id + 1;
        }

        Ok(())
    }

    pub fn get<T: Handleable>(&self, id: HandleId) -> Result<Handle<T>, ErrorCode> {
        self.get_any(id)?
            .downcast::<T>()
            .ok_or(ErrorCode::InvalidHandleType)
    }

    fn get_any(&self, id: HandleId) -> Result<AnyHandle, ErrorCode> {
        let mutable = self.mutable.lock();
        mutable
            .handles
            .get(&id.as_usize())
            .cloned()
            .ok_or(ErrorCode::HandleNotFound)
    }

    pub fn get2<T1: Handleable, T2: Handleable>(
        &self,
        id1: HandleId,
        id2: HandleId,
    ) -> Result<(Handle<T1>, Handle<T2>), ErrorCode> {
        let mutable = self.mutable.lock();
        let Some(handle1) = mutable.handles.get(&id1.as_usize()) else {
            return Err(ErrorCode::HandleNotFound);
        };

        let Some(handle2) = mutable.handles.get(&id2.as_usize()) else {
            return Err(ErrorCode::HandleNotFound);
        };

        let handle1 = handle1
            .clone()
            .downcast::<T1>()
            .ok_or(ErrorCode::InvalidHandleType)?;
        let handle2 = handle2
            .clone()
            .downcast::<T2>()
            .ok_or(ErrorCode::InvalidHandleType)?;
        Ok((handle1, handle2))
    }

    pub fn remove(&self, id: HandleId) -> Result<AnyHandle, ErrorCode> {
        let mut mutable = self.mutable.lock();
        let handle = mutable
            .handles
            .remove(&id.as_usize())
            .ok_or(ErrorCode::HandleNotFound)?;

        mutable.allocate_id_from = min(mutable.allocate_id_from, id.as_usize());
        Ok(handle)
    }
}

impl Handleable for HandleSpace {
    fn is_duplicatable(&self) -> bool {
        false
    }
}

impl HandleSpace {
    pub fn destroy(&self) {
        let (threads, mut handles) = {
            let mut mutable = self.mutable.lock();
            mutable.destroyed = true;
            (
                mem::take(&mut mutable.threads),
                mem::take(&mut mutable.handles),
            )
        };

        // Terminate threads.
        for thread in threads {
            thread.destroy();
        }

        for (_, handle) in handles.drain() {
            if let Some(hspace) = handle.downcast::<HandleSpace>() {
                hspace.object().destroy();
            }
        }
    }
}

pub fn sys_hspace_create(
    current: &SharedRef<Thread>,
    _ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let current_hspace = current.hspace();
    if current_hspace.depth >= MAX_DEPTH {
        return Err(ErrorCode::TooDeep);
    }

    let new_hspace = SharedRef::new(HandleSpace::new(current_hspace.depth + 1))?;
    let handle = Handle::new(new_hspace.clone(), HandleRight::WRITE);
    let id = match current_hspace.insert(handle) {
        Ok(id) => id,
        Err(err) => {
            new_hspace.destroy();
            return Err(err);
        }
    };
    Ok(SyscallOutput::Done(id.as_usize()))
}

pub fn sys_hspace_move(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let dst_id = HandleId::new(ctx.a0);
    let handle_id = HandleId::new(ctx.a1);
    let rights = HandleRight::from_raw(ctx.a2)?;

    let current_hspace = current.hspace();
    let dst_handle = current_hspace.get::<HandleSpace>(dst_id)?;
    let dst = dst_handle.authorize(HandleRight::WRITE)?;
    let new_id = current_hspace.do_move(handle_id, &dst, rights)?;
    Ok(SyscallOutput::Done(new_id.as_usize()))
}

pub fn sys_handle_duplicate(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let handle_id = HandleId::new(ctx.a0);
    let rights = HandleRight::from_raw(ctx.a1)?;

    let new_id = current.hspace().duplicate(handle_id, rights)?;
    Ok(SyscallOutput::Done(new_id.as_usize()))
}

pub fn sys_handle_close(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let handle_id = HandleId::new(ctx.a0);
    let handle = current.hspace().remove(handle_id)?;
    if let Some(hspace) = handle.downcast::<HandleSpace>() {
        hspace.object().destroy();
    }

    Ok(SyscallOutput::Done(0))
}
