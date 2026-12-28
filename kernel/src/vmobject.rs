use core::cmp::min;
use core::num::NonZeroUsize;

use ftl_types::error::ErrorCode;
use ftl_types::handle::HandleId;
use ftl_types::handle::HandleRight;
use ftl_types::thread::SyscallRegs;
use ftl_types::vmo::SupplyMode;
use ftl_utils::alignment::is_aligned;
use ftl_utils::radix_tree::RadixTree;
use ftl_utils::spinlock::SpinLock;

use crate::address::PAddr;
use crate::address::UAddr;
use crate::address::USlice;
use crate::address::VAddr;
use crate::arch;
use crate::arch::MIN_PAGE_SIZE;
use crate::handle::Handle;
use crate::handle::Handleable;
use crate::memory::PAGE_ALLOCATOR;
use crate::memory::PageType;
use crate::quota::Charge;
use crate::quota::MemoryQuota;
use crate::quota::Quota;
use crate::quota::Reservation;
use crate::shared_ref::SharedRef;
use crate::syscall::SyscallOutput;
use crate::thread::Thread;

const MAX_COPY_LEN: usize = 64 * 1024;

/// A physical memory page.
struct Page {
    /// Non-zero so that `Option<Page>` does not take extra space.
    paddr: NonZeroUsize,
}

impl Page {
    /// Allocates a zero-filled page.
    fn allocate_zeroed() -> Result<Self, ErrorCode> {
        Self::allocate_with(PageType::Zeroed)
    }

    /// Allocates a page without zeroing it.
    ///
    /// The caller must initialize the page before mapping it.
    fn allocate_dirty() -> Result<Self, ErrorCode> {
        Self::allocate_with(PageType::Dirty)
    }

    fn allocate_with(page_type: PageType) -> Result<Self, ErrorCode> {
        let paddr = PAGE_ALLOCATOR
            .alloc(MIN_PAGE_SIZE, page_type)
            .ok_or(ErrorCode::OutOfMemory)?;

        let Some(paddr) = NonZeroUsize::new(paddr.as_usize()) else {
            return Err(ErrorCode::OutOfMemory);
        };

        Ok(Self { paddr })
    }

    fn paddr(&self) -> PAddr {
        PAddr::new(self.paddr.get())
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: This struct owns the page.
        unsafe { PAGE_ALLOCATOR.free(self.paddr(), MIN_PAGE_SIZE) };
    }
}

struct Mutable {
    pages: RadixTree<Page, 16>,
    charge: Charge<MemoryQuota>,
}

impl Mutable {
    /// Returns the page at the given index. Returns `None` if the page is not present.
    fn get(&self, index: usize) -> Option<&Page> {
        self.pages.get(index)
    }

    /// Returns the page at the given index. If the page is not present, it
    /// is allocated on demand.
    fn get_or_fill(&mut self, quota: &Quota, index: usize) -> Result<PAddr, ErrorCode> {
        if let Some(page) = self.get(index) {
            return Ok(page.paddr());
        }

        let reservation = quota.reserve::<MemoryQuota>(MIN_PAGE_SIZE)?;
        let page = Page::allocate_zeroed()?;
        let paddr = page.paddr();
        self.insert(index, page, reservation)?;
        Ok(paddr)
    }

    fn insert(
        &mut self,
        index: usize,
        page: Page,
        reservation: Reservation<'_, MemoryQuota>,
    ) -> Result<(), ErrorCode> {
        if self.pages.try_insert(index, page).is_err() {
            return Err(ErrorCode::OutOfMemory);
        }

        self.charge.commit(reservation);
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Zeroed,
    User,
}

/// A virtually-contiguous memory region.
pub struct VmObject {
    quota: SharedRef<Quota>,
    source: Source,
    mutable: SpinLock<Mutable>,
    len: usize,
}

impl VmObject {
    pub fn new_zeroed(quota: SharedRef<Quota>, len: usize) -> Result<SharedRef<Self>, ErrorCode> {
        Self::new(quota, len, Source::Zeroed)
    }

    pub fn new_user(quota: SharedRef<Quota>, len: usize) -> Result<SharedRef<Self>, ErrorCode> {
        Self::new(quota, len, Source::User)
    }

    fn new(
        quota: SharedRef<Quota>,
        len: usize,
        source: Source,
    ) -> Result<SharedRef<Self>, ErrorCode> {
        if len == 0 || !is_aligned(len, MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        let charge = Charge::new(quota.clone());
        SharedRef::new(Self {
            quota,
            len,
            source,
            mutable: SpinLock::new(Mutable {
                pages: RadixTree::new(len / MIN_PAGE_SIZE),
                charge,
            }),
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    fn get_page(&self, index: usize) -> Result<PAddr, ErrorCode> {
        let mut mutable = self.mutable.lock();
        match self.source {
            Source::Zeroed => mutable.get_or_fill(&self.quota, index),
            // User VMOs are filled by the user explicitly. If the page
            // is not present, just return an error.
            Source::User => {
                let Some(page) = mutable.get(index) else {
                    return Err(ErrorCode::PageAbsent);
                };

                Ok(page.paddr())
            }
        }
    }

    pub fn ensure_page(&self, index: usize) -> Result<PAddr, ErrorCode> {
        if index >= self.len / MIN_PAGE_SIZE {
            return Err(ErrorCode::OutOfBounds);
        }

        self.get_page(index)
    }

    /// Fill pages in a user-paged VMO.
    pub fn supply(&self, mode: SupplyMode, offset: usize, uslice: USlice) -> Result<(), ErrorCode> {
        if self.source != Source::User {
            return Err(ErrorCode::Unsupported);
        }

        if !is_aligned(offset, MIN_PAGE_SIZE) || !is_aligned(uslice.len(), MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        let end = offset
            .checked_add(uslice.len())
            .ok_or(ErrorCode::OutOfBounds)?;

        if end > self.len {
            return Err(ErrorCode::OutOfBounds);
        }

        // Fill each page, starting at the offset, from the user slice.
        let mut off = 0;
        while off < uslice.len() {
            let index = (offset + off) / MIN_PAGE_SIZE;

            // Skip present pages.
            if self.mutable.lock().get(index).is_some() {
                off += MIN_PAGE_SIZE;
                continue;
            }

            let reservation = self.quota.reserve::<MemoryQuota>(MIN_PAGE_SIZE)?;

            let page = match mode {
                SupplyMode::Copy => {
                    // Copy the buffer to a new page.
                    // TODO: Copy-on-write to share the same physical page.
                    let page = Page::allocate_dirty()?;
                    let src = uslice.subslice(off, MIN_PAGE_SIZE)?;
                    let page_slice = PageSlice::new(page.paddr(), 0, MIN_PAGE_SIZE)?;
                    page_slice.read_user(src)?;
                    page
                }
            };

            // Register the page into the VMO.
            //
            // When the userspace page fault handler resumes the page-faulted
            // thread, it will trigger another page fault on this VMO, kernel
            // finds this new page, and resolves it.
            let mut mutable = self.mutable.lock();
            if mutable.get(index).is_none() {
                mutable.insert(index, page, reservation)?;
            }

            off += MIN_PAGE_SIZE;
        }

        Ok(())
    }

    /// Copies present pages in the range into a new VMO.
    ///
    /// This method copies from `offset` to `offset + len` , and the newly
    /// created VMO will be `len` bytes long.
    pub fn snapshot(
        &self,
        quota: SharedRef<Quota>,
        offset: usize,
        len: usize,
    ) -> Result<SharedRef<Self>, ErrorCode> {
        if !is_aligned(offset, MIN_PAGE_SIZE) || !is_aligned(len, MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        let end = offset.checked_add(len).ok_or(ErrorCode::OutOfBounds)?;
        if end > self.len {
            return Err(ErrorCode::OutOfBounds);
        }

        // Allocate a new VMO.
        let new_vmo = Self::new(quota, len, self.source)?;

        // Copy each present page in the range.
        // FIXME: If VMO is large, this could block the kernel for a long time.
        let mut new_mutable = new_vmo.mutable.lock();
        let mutable = self.mutable.lock();
        let start_index = offset / MIN_PAGE_SIZE;
        let end_index = end / MIN_PAGE_SIZE;
        let mut next = start_index;
        while let Some((index, page)) = mutable.pages.find_next(next) {
            if index >= end_index {
                break;
            }

            next = index + 1;

            // Copy the page.
            // TODO: Copy-on-write to share the same physical page.
            let reservation = new_vmo.quota.reserve::<MemoryQuota>(MIN_PAGE_SIZE)?;
            let new_page = Page::allocate_dirty()?;
            let src: *const u8 = arch::paddr2vaddr(page.paddr()).as_ptr();
            let dst: *mut u8 = arch::paddr2vaddr(new_page.paddr()).as_mut_ptr();

            // SAFETY: We still have references to the pages, so they won't be
            //         freed while copying.
            unsafe { core::ptr::copy_nonoverlapping(src, dst, MIN_PAGE_SIZE) };

            // Insert the new page into the new VMO.
            new_mutable.insert(index - start_index, new_page, reservation)?;
        }

        drop(new_mutable);
        Ok(new_vmo)
    }

    /// Copies the VMO into a user slice.
    pub fn read_user(&self, offset: usize, uslice: USlice) -> Result<usize, ErrorCode> {
        let mut off = 0;
        let result = self.read_write(offset, uslice.len(), |page_slice| {
            let dst = uslice.subslice(off, page_slice.len())?;
            let written_len = page_slice.write_user(dst)?;
            off += written_len;
            Ok(written_len)
        });

        match result {
            Ok(read_len) => Ok(read_len),
            Err(_) if off > 0 => Ok(off),
            Err(error) => Err(error),
        }
    }

    pub fn write(&self, offset: usize, buf: &[u8]) -> Result<(), ErrorCode> {
        let mut off = 0;
        self.read_write(offset, buf.len(), |page_slice| {
            let copy_len = page_slice.len();
            page_slice.write(&buf[off..off + copy_len])?;
            off += copy_len;
            Ok(copy_len)
        })?;

        Ok(())
    }

    pub fn write_user(&self, offset: usize, uslice: USlice) -> Result<(), ErrorCode> {
        let mut off = 0;
        self.read_write(offset, uslice.len(), |page_slice| {
            let copy_len = page_slice.len();
            let src = uslice.subslice(off, copy_len)?;
            page_slice.read_user(src)?;
            off += copy_len;
            Ok(copy_len)
        })?;

        Ok(())
    }

    /// Visits the memory region in page-aligned chunks, until `f` returns
    /// fewer bytes than given (i.e. partial read/write). Returns the total
    /// number of bytes handled.
    ///
    /// `vmo_offset` and `len` don't need to be page-aligned.
    fn read_write<F>(&self, mut vmo_offset: usize, len: usize, mut f: F) -> Result<usize, ErrorCode>
    where
        F: FnMut(PageSlice) -> Result<usize, ErrorCode>,
    {
        let end = vmo_offset.checked_add(len).ok_or(ErrorCode::OutOfBounds)?;

        if end > self.len {
            return Err(ErrorCode::OutOfBounds);
        }

        let mut remaining = len;
        while remaining > 0 {
            let page_index = vmo_offset / MIN_PAGE_SIZE;
            let page_offset = vmo_offset % MIN_PAGE_SIZE;
            let page_len = min(remaining, MIN_PAGE_SIZE - page_offset);

            let paddr = self.get_page(page_index)?;
            let page_slice = PageSlice::new(paddr, page_offset, page_len)?;

            // Note: Do not hold the VMO lock before calling the callback.
            //
            // When the callback accesses an unmapped user page, it may cause
            // a page fault on this VMO, causing a dead lock.
            let n = f(page_slice)?;
            vmo_offset += n;
            remaining -= n;
            if n < page_len {
                break;
            }
        }

        Ok(len - remaining)
    }
}

impl Handleable for VmObject {}

/// A slice of a page.
///
/// This provides access without creating a Rust reference to the page data,
/// which might also be mapped into userspace.
struct PageSlice {
    vaddr: VAddr,
    len: usize,
}

impl PageSlice {
    fn new(paddr: PAddr, offset: usize, len: usize) -> Result<Self, ErrorCode> {
        let end = offset.checked_add(len).ok_or(ErrorCode::OutOfBounds)?;
        if end > MIN_PAGE_SIZE {
            return Err(ErrorCode::OutOfBounds);
        }

        let vaddr = arch::paddr2vaddr(paddr)
            .add(offset)
            .ok_or(ErrorCode::OutOfBounds)?;

        Ok(Self { vaddr, len })
    }

    fn len(&self) -> usize {
        self.len
    }

    fn write(&self, buf: &[u8]) -> Result<(), ErrorCode> {
        if buf.len() != self.len {
            return Err(ErrorCode::InvalidArg);
        }

        unsafe {
            let src = buf.as_ptr();
            let dst = self.vaddr.as_mut_ptr();
            core::ptr::copy(src, dst, self.len);
        }

        Ok(())
    }

    fn read_user(&self, uslice: USlice) -> Result<(), ErrorCode> {
        // SAFETY: Pages are not freed until the VMO is dropped.
        unsafe { uslice.do_read(self.vaddr.as_mut_ptr(), self.len) }
    }

    fn write_user(&self, uslice: USlice) -> Result<usize, ErrorCode> {
        // SAFETY: Pages are not freed until the VMO is dropped.
        unsafe { uslice.do_write(self.vaddr.as_ptr(), self.len) }
    }
}

pub fn sys_vmo_create_zeroed(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let quota_id = HandleId::new(ctx.a0);
    let len = ctx.a1;

    let hspace = current.hspace();
    let quota_handle = hspace.get::<Quota>(quota_id)?;
    let quota = quota_handle.authorize(HandleRight::CHARGE)?;
    let vmo = VmObject::new_zeroed(quota, len)?;
    let rights = HandleRight::READ | HandleRight::WRITE;
    let handle = Handle::new(vmo, rights);
    let id = hspace.insert(handle)?;
    Ok(SyscallOutput::Done(id.as_usize()))
}

pub fn sys_vmo_create_user(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let quota_id = HandleId::new(ctx.a0);
    let len = ctx.a1;

    let hspace = current.hspace();
    let quota_handle = hspace.get::<Quota>(quota_id)?;
    let quota = quota_handle.authorize(HandleRight::CHARGE)?;
    let vmo = VmObject::new_user(quota, len)?;
    let rights = HandleRight::READ | HandleRight::WRITE;
    let handle = Handle::new(vmo, rights);
    let id = hspace.insert(handle)?;
    Ok(SyscallOutput::Done(id.as_usize()))
}

pub fn sys_vmo_read(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let id = HandleId::new(ctx.a0);
    let offset = ctx.a1;
    let uaddr = UAddr::new(ctx.a2);
    let len = min(ctx.a3, MAX_COPY_LEN);

    let uslice = USlice::new(uaddr, len)?;
    let vmo_handle = current.hspace().get::<VmObject>(id)?;
    let vmo = vmo_handle.authorize(HandleRight::READ)?;

    let read_len = vmo.read_user(offset, uslice)?;
    Ok(SyscallOutput::Done(read_len))
}

pub fn sys_vmo_write(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let id = HandleId::new(ctx.a0);
    let offset = ctx.a1;
    let uaddr = UAddr::new(ctx.a2);
    let len = min(ctx.a3, MAX_COPY_LEN);

    let uslice = USlice::new(uaddr, len)?;
    let vmo_handle = current.hspace().get::<VmObject>(id)?;
    let vmo = vmo_handle.authorize(HandleRight::WRITE)?;

    vmo.write_user(offset, uslice)?;
    Ok(SyscallOutput::Done(len))
}

pub fn sys_vmo_supply(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let id = HandleId::new(ctx.a0);
    let offset = ctx.a1;
    let mode = SupplyMode::from_usize(ctx.a2).ok_or(ErrorCode::InvalidArg)?;
    let uaddr = UAddr::new(ctx.a3);
    let len = min(ctx.a4, MAX_COPY_LEN);

    let uslice = USlice::new(uaddr, len)?;
    let vmo_handle = current.hspace().get::<VmObject>(id)?;
    let vmo = vmo_handle.authorize(HandleRight::WRITE)?;

    vmo.supply(mode, offset, uslice)?;
    Ok(SyscallOutput::Done(len))
}

pub fn sys_vmo_snapshot(
    current: &SharedRef<Thread>,
    ctx: &SyscallRegs,
) -> Result<SyscallOutput, ErrorCode> {
    let quota_id = HandleId::new(ctx.a0);
    let id = HandleId::new(ctx.a1);
    let offset = ctx.a2;
    let len = ctx.a3;

    let hspace = current.hspace();
    let (quota_handle, vmo_handle) = hspace.get2::<Quota, VmObject>(quota_id, id)?;
    let quota = quota_handle.authorize(HandleRight::CHARGE)?;
    let vmo = vmo_handle.authorize(HandleRight::READ)?;

    let new_vmo = vmo.snapshot(quota, offset, len)?;
    let rights = HandleRight::READ | HandleRight::WRITE;
    let handle = Handle::new(new_vmo, rights);
    let id = hspace.insert(handle)?;
    Ok(SyscallOutput::Done(id.as_usize()))
}
