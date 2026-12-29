use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::max;
use core::cmp::min;
use core::mem;
use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ops::DerefMut;
use core::slice;

use ftl::mutex::Mutex;
use ftl::quota::Quota;
use ftl::trace;
use ftl::vmo::Vmo;
use ftl::vmspace::VmSpace;
use ftl::warn;
use ftl_elf::Elf;
use ftl_elf::PhdrType;
use ftl_types::error::ErrorCode;
use ftl_types::thread::PageFaultInfo;
use ftl_types::vmspace::PageAttrs;
use ftl_utils::alignment::align_down;
use ftl_utils::alignment::align_up;
use ftl_utils::alignment::is_aligned;

use crate::futex::FutexTable;
use crate::types::c_int;
use crate::types::errno::Errno;
use crate::types::sys::auxv::AT_BASE;
use crate::types::sys::auxv::AT_EGID;
use crate::types::sys::auxv::AT_ENTRY;
use crate::types::sys::auxv::AT_EUID;
use crate::types::sys::auxv::AT_EXECFN;
use crate::types::sys::auxv::AT_GID;
use crate::types::sys::auxv::AT_PAGESZ;
use crate::types::sys::auxv::AT_PHDR;
use crate::types::sys::auxv::AT_PHENT;
use crate::types::sys::auxv::AT_PHNUM;
use crate::types::sys::auxv::AT_RANDOM;
use crate::types::sys::auxv::AT_RANDOM_LEN;
use crate::types::sys::auxv::AT_UID;
use crate::types::sys::mman::PROT_EXEC;
use crate::types::sys::mman::PROT_READ;
use crate::types::sys::mman::PROT_WRITE;
use crate::user::UserBufMut;
use crate::vfs::Context;
use crate::vfs::FileLike;
use crate::vfs::INode;
use crate::vfs::PathNode;

pub(crate) const PAGE_SIZE: usize = 4096; // TODO: system call?
const STACK_BOTTOM: usize = 0x7000_0000;
pub(crate) const STACK_SIZE: usize = 8 * 1024 * 1024;
const BRK_END: usize = INTERP_BASE;
const MMAP_START: usize = STACK_BOTTOM + STACK_SIZE;
pub(crate) const USER_END: usize = 0x7ffe_0000_0000;
const PIE_BASE: usize = 0x0040_0000;
const INTERP_BASE: usize = 0x6000_0000;

#[derive(Clone, Copy)]
struct Brk {
    /// The start of the heap.
    start: usize,
    /// The end of the heap.
    end: usize,
    /// The current break address.
    current: usize,
    /// The current break address, aligned to the page boundary.
    current_aligned: usize,
}

impl Brk {
    fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            current: start,
            current_aligned: start,
        }
    }
}

#[derive(Clone)]
pub enum MapType {
    Private,
    Shared { futexes: Arc<FutexTable> },
}

// TODO: Do we really need to track mappings in the system? Can't we just use
//       kernel's mappings?
#[derive(Clone)]
struct Mapping {
    start: usize,
    len: usize,
    attrs: PageAttrs,
    map_type: MapType,
    vmo: Arc<Vmo>,
    /// The offset in the VMO.
    offset: usize,
    /// The backing file.
    file: Option<BackingFile>,
}

#[derive(Clone)]
struct BackingFile {
    file: Arc<dyn FileLike>,
    /// The start offset in the file.
    offset: usize,
    /// The end offset in the file.
    offset_end: usize,
}

impl Mapping {
    fn new(start: usize, len: usize, attrs: PageAttrs, vmo: Vmo) -> Self {
        Self {
            start,
            len,
            attrs,
            map_type: MapType::Private,
            vmo: Arc::new(vmo),
            offset: 0,
            file: None,
        }
    }

    fn page_filler(&self, addr: usize) -> Option<PageFiller> {
        let Some(backing_file) = &self.file else {
            // Not a file-backed mapping (zeroed pages). We don't need to fill
            // it, as kernel will do it automatically.
            return None;
        };

        let mapping_offset = addr - self.start;
        let vmo_offset = self.offset + mapping_offset;
        let file_offset = backing_file.offset + mapping_offset;
        let len = min(
            PAGE_SIZE,
            backing_file.offset_end.saturating_sub(file_offset),
        );

        Some(PageFiller {
            vmo: self.vmo.clone(),
            file: backing_file.file.clone(),
            file_offset,
            vmo_offset,
            len,
        })
    }

    fn end(&self) -> usize {
        self.start + self.len
    }

    fn overlaps_with(&self, start: usize, end: usize) -> bool {
        start < self.end() && self.start < end
    }

    fn overlapping_len(&self, start: usize, end: usize) -> usize {
        let min_end = min(self.end(), end);
        let max_start = max(self.start, start);
        min_end.saturating_sub(max_start)
    }
}

pub struct Mutable {
    mappings: Vec<Mapping>,
    brk: Brk,
}

impl Mutable {
    fn is_available_range(&self, addr: usize, len: usize) -> bool {
        let Some(end) = addr.checked_add(len) else {
            return false;
        };

        if !is_aligned(addr, PAGE_SIZE) || addr < MMAP_START || end > USER_END {
            return false;
        }

        !self.mappings.iter().any(|m| m.overlaps_with(addr, end))
    }

    /// Splits a mapping at `addr` into two mappings.
    fn split_at(&mut self, addr: usize) {
        // Find the mapping containing `addr`.
        let Some(left) = self.mappings.iter_mut().find(|m| {
            // Avoid "<=" intentionally to prevent creating empty mappings.
            m.start < addr && addr < m.end()
        }) else {
            return;
        };

        let file = if let Some(file) = &left.file {
            Some(BackingFile {
                offset: file.offset + (addr - left.start),
                offset_end: file.offset_end,
                file: file.file.clone(),
            })
        } else {
            None
        };

        // New mapping.
        let right = Mapping {
            start: addr,
            len: left.end() - addr,
            attrs: left.attrs,
            map_type: left.map_type.clone(),
            vmo: left.vmo.clone(),
            offset: left.offset + (addr - left.start),
            file,
        };

        // Shrink the range of the original mapping.
        left.len = addr - left.start;

        // Insert the new one.
        insert_mapping(&mut self.mappings, right);
    }
}

fn insert_mapping(mappings: &mut Vec<Mapping>, mapping: Mapping) {
    let index = mappings.partition_point(|m| m.start < mapping.start);
    mappings.insert(index, mapping);
}

/// A virtual memory space.
pub struct Vm {
    quota: Arc<Quota>,
    vmspace: VmSpace,
    auxv: Arc<[u8]>,
    exe: Arc<PathNode>,
    futexes: Arc<FutexTable>,
    mutable: Mutex<Mutable>,
}

impl Vm {
    pub fn create(
        quota: &Arc<Quota>,
        root_vmspace: &VmSpace,
        root_dir: &Arc<PathNode>,
        elf_file: Arc<dyn FileLike>,
        exe: Arc<PathNode>,
        execfn: &[u8],
        argv: &[&[u8]],
        envp: &[&[u8]],
    ) -> Result<(Vm, usize, usize), Errno> {
        let vmspace = root_vmspace.try_clone(quota)?;

        let mut mappings = Vec::new();
        let elf = load_elf(quota, &vmspace, &elf_file, &mut mappings, PIE_BASE)?;

        // Find the end of the program segments.
        // TODO: Can we guarantee that mappings is not empty?
        let brk_start = mappings
            .iter()
            .map(|mapping| mapping.start + mapping.len)
            .max()
            .unwrap_or(0);
        let brk_end = BRK_END;

        // If it is a dynamic executable, load the interpreter ELF.
        let interp = match &elf.interp {
            Some(path) => {
                if !path.starts_with(b"/") {
                    warn!(
                        "relative interpreter path is not supported: {}",
                        path.escape_ascii()
                    );
                    return Err(Errno::ENOEXEC);
                }

                let INode::File(interp_file) = root_dir.lookup(path)?.inode().clone() else {
                    return Err(Errno::EISDIR);
                };

                let interp = load_elf(quota, &vmspace, &interp_file, &mut mappings, INTERP_BASE)?;
                Some(interp)
            }
            None => None,
        };

        let stack = Vmo::create_zeroed(quota, STACK_SIZE)?;
        let (sp, auxv) = prepare_stack(
            &stack,
            STACK_BOTTOM,
            STACK_SIZE,
            execfn,
            argv,
            envp,
            &elf,
            interp.as_ref(),
        )?;

        let attrs = PageAttrs::READ | PageAttrs::WRITE;
        vmspace.map(&stack, STACK_BOTTOM, 0, STACK_SIZE, attrs)?;
        let mapping = Mapping::new(STACK_BOTTOM, STACK_SIZE, attrs, stack);
        mappings.push(mapping);
        mappings.sort_by_key(|m| m.start);

        let vm = Vm {
            quota: quota.clone(),
            vmspace,
            auxv,
            exe,
            futexes: Arc::new(FutexTable::new()),
            mutable: Mutex::new(Mutable {
                mappings,
                brk: Brk::new(brk_start, brk_end),
            }),
        };

        let entry = match &interp {
            Some(interp) => interp.entry,
            None => elf.entry,
        };

        Ok((vm, entry, sp))
    }

    pub fn quota(&self) -> &Quota {
        &self.quota
    }

    pub fn auxv(&self) -> &Arc<[u8]> {
        &self.auxv
    }

    pub fn exe(&self) -> &Arc<PathNode> {
        &self.exe
    }

    /// Returns the futex table and the key for the futex at `addr`.
    pub fn futex_at(&self, addr: usize) -> (Arc<FutexTable>, usize) {
        let mutable = self.mutable.lock();
        let index = mutable.mappings.partition_point(|m| m.end() <= addr);

        if let Some(mapping) = mutable.mappings.get(index)
            && let MapType::Shared { futexes } = &mapping.map_type
            && mapping.start <= addr
        {
            // The addr is in a shared mapping.
            let offset = mapping.offset + (addr - mapping.start);
            return (futexes.clone(), offset);
        }

        // The addr is in a private mapping.
        (self.futexes.clone(), addr)
    }

    pub fn vmspace(&self) -> &VmSpace {
        &self.vmspace
    }

    pub fn mmap_anonymous(
        &self,
        addr: usize,
        len: usize,
        prot: c_int,
        fixed: bool,
        map_type: MapType,
    ) -> Result<usize, Errno> {
        self.mmap(addr, len, prot, fixed, map_type, None)
    }

    pub fn mmap_file(
        &self,
        addr: usize,
        len: usize,
        prot: c_int,
        fixed: bool,
        file: Arc<dyn FileLike>,
        offset: usize,
    ) -> Result<usize, Errno> {
        if !is_aligned(offset, PAGE_SIZE) {
            return Err(Errno::EINVAL);
        }

        let file_size = file.size().map_err(|_| Errno::ENODEV)?;

        let Some(len_aligned) = len.checked_next_multiple_of(PAGE_SIZE) else {
            return Err(Errno::ENOMEM);
        };

        let offset_end = min(file_size, offset.saturating_add(len_aligned));
        let backing_file = BackingFile {
            file,
            offset,
            offset_end: max(offset, offset_end),
        };

        // TODO: Support MAP_SHARED.
        self.mmap(addr, len, prot, fixed, MapType::Private, Some(backing_file))
    }

    fn mmap(
        &self,
        addr: usize,
        len: usize,
        prot: c_int,
        fixed: bool,
        map_type: MapType,
        file: Option<BackingFile>,
    ) -> Result<usize, Errno> {
        if len == 0 {
            return Err(Errno::EINVAL);
        }

        let Some(len) = len.checked_next_multiple_of(PAGE_SIZE) else {
            return Err(Errno::ENOMEM);
        };

        let attrs = attrs_from_prot(prot);

        // Allocate a VMO.
        let vmo = match file {
            Some(_) => Vmo::create_user(&self.quota, len)?,
            None => Vmo::create_zeroed(&self.quota, len)?,
        };

        // Find a space to map the new region. This must be done while holding
        // the lock to prevent other threads from picking the same address.
        let mut mutable = self.mutable.lock();
        let uaddr = if fixed {
            let end = validate_mapping_range(addr, len)?;
            // Unmap the existing region if it overlaps with the requested
            // range, as per the POSIX:
            //
            // > The mapping established by mmap() shall replace any previous mappings
            // >
            // > https://pubs.opengroup.org/onlinepubs/9799919799/functions/mmap.html
            self.unmap_locked(&mut mutable, addr, end)?;
            addr
        } else if addr != 0 && mutable.is_available_range(addr, len) {
            // If !MAP_FIXED, the address is just a hint. Use it only if it's
            // not mapped already.
            addr
        } else {
            // Any addresses are allowed.
            let mut uaddr = MMAP_START;
            for mapping in &mutable.mappings {
                let end = uaddr.checked_add(len).ok_or(Errno::ENOMEM)?;
                if !mapping.overlaps_with(uaddr, end) {
                    // [uaddr, end) might be available. Continue checking
                    // remaining mappings to make sure it doesn't overlap
                    // with any.
                    continue;
                }

                // The range is already mapped. Try the next hole.
                uaddr = mapping.end();
            }

            // Check if the new mapping overlaps with the system's memory area.
            let end = uaddr.checked_add(len).ok_or(Errno::ENOMEM)?;
            if end > USER_END {
                return Err(Errno::ENOMEM);
            }

            uaddr
        };

        self.vmspace.map(&vmo, uaddr, 0, len, attrs)?;
        let mut mapping = Mapping::new(uaddr, len, attrs, vmo);
        mapping.map_type = map_type;
        mapping.file = file;
        insert_mapping(&mut mutable.mappings, mapping);

        Ok(uaddr)
    }

    pub fn munmap(&self, addr: usize, len: usize) -> Result<(), Errno> {
        let end = validate_mapping_range(addr, len)?;
        let mut mutable = self.mutable.lock();
        self.unmap_locked(&mut mutable, addr, end)
    }

    fn unmap_locked(&self, mutable: &mut Mutable, addr: usize, end: usize) -> Result<(), Errno> {
        self.vmspace.unmap(addr, end - addr)?;

        // Update our own mapping state.
        mutable.split_at(addr);
        mutable.split_at(end);
        mutable.mappings.retain(|m| !m.overlaps_with(addr, end));
        Ok(())
    }

    /// Discards the pages in the range (`MADV_DONTNEED`).
    pub fn discard(&self, addr: usize, len: usize) -> Result<(), Errno> {
        if len == 0 {
            return Ok(());
        }

        let end = validate_mapping_range(addr, len)?;
        let mut mutable = self.mutable.lock();
        mutable.split_at(addr);
        mutable.split_at(end);

        for mapping in &mut mutable.mappings {
            if !mapping.overlaps_with(addr, end) {
                continue;
            }

            match mapping.map_type {
                MapType::Private => {
                    // Replace the VMO with a fresh one. The split_at above ensures
                    // that the mapping is fully within the range.
                    let vmo = match mapping.file {
                        Some(_) => Vmo::create_user(&self.quota, mapping.len)?,
                        None => Vmo::create_zeroed(&self.quota, mapping.len)?,
                    };

                    // Remap the VMO.
                    self.vmspace.unmap(mapping.start, mapping.len)?;
                    self.vmspace
                        .map(&vmo, mapping.start, 0, mapping.len, mapping.attrs)?;
                    mapping.vmo = Arc::new(vmo);
                    mapping.offset = 0;
                }
                MapType::Shared { .. } => {
                    // Other processes may still use the pages.
                }
            }
        }

        Ok(())
    }

    pub fn mprotect(&self, addr: usize, len: usize, prot: c_int) -> Result<(), Errno> {
        let attrs = attrs_from_prot(prot);
        let end = validate_mapping_range(addr, len)?;

        if prot & !(PROT_READ | PROT_WRITE | PROT_EXEC) != 0 {
            return Err(Errno::EINVAL);
        }

        let mut mutable = self.mutable.lock();

        // Check if the range is fully mapped.
        let mut aligned_len = end - addr;
        for mapping in &mutable.mappings {
            aligned_len -= mapping.overlapping_len(addr, end);
        }

        // Return ENOMEM if the range contains unmapped pages.
        if aligned_len != 0 {
            return Err(Errno::ENOMEM);
        }

        self.vmspace.permit(addr, end - addr, attrs)?;

        // Update our own mapping state.
        mutable.split_at(addr);
        mutable.split_at(end);
        for mapping in &mut mutable.mappings {
            if mapping.overlaps_with(addr, end) {
                mapping.attrs = attrs;
            }
        }

        Ok(())
    }

    pub fn is_mapped(&self, addr: usize) -> bool {
        let mutable = self.mutable.lock();
        mutable
            .mappings
            .iter()
            .any(|m| m.start <= addr && addr < m.end())
    }

    pub fn handle_page_fault(&self, addr: usize, info: PageFaultInfo) -> Result<(), Errno> {
        if info.reason() != ErrorCode::PageAbsent {
            return Err(Errno::EFAULT);
        }

        let mutable = self.mutable.lock();

        // Find the mapping containing addr.
        let mapping = mutable
            .mappings
            .iter()
            .find(|m| m.start <= addr && addr < m.end())
            .ok_or(Errno::EFAULT)?;

        // Check if the access is allowed.
        if !mapping.attrs.contains(info.access()) {
            return Err(Errno::EFAULT);
        }

        let aligned_addr = align_down(addr, PAGE_SIZE);
        let Some(filler) = mapping.page_filler(aligned_addr) else {
            // The page fault occurred in a zeroed VMO, which means kernel
            // failed to fill the page somehow. We can't resolve this case.
            return Err(Errno::EFAULT);
        };

        drop(mutable);
        filler.fill()?;
        Ok(())
    }

    /// Writes `buf` to the user memory at `addr`.
    ///
    /// This is useful when you want to write to another process's memory.
    pub fn write(&self, addr: usize, buf: &[u8]) -> Result<(), Errno> {
        let end = addr.checked_add(buf.len()).ok_or(Errno::EFAULT)?;

        // Find the mapping containing `addr`.
        let mutable = self.mutable.lock();
        let mapping = mutable
            .mappings
            .iter()
            .find(|m| m.start <= addr && end <= m.end())
            .ok_or(Errno::EFAULT)?;

        if !mapping.attrs.contains(PageAttrs::WRITE) {
            return Err(Errno::EFAULT);
        }

        let vmo_offset = mapping.offset + (addr - mapping.start);
        loop {
            match mapping.vmo.write_all(vmo_offset, buf) {
                Ok(()) => {
                    return Ok(());
                }
                Err(ErrorCode::PageAbsent) => {
                    // Handle a page fault, and try again.
                    let aligned_addr = align_down(addr, PAGE_SIZE);
                    for page in (aligned_addr..end).step_by(PAGE_SIZE) {
                        if let Some(filler) = mapping.page_filler(page) {
                            filler.fill()?;
                        }
                    }
                }
                Err(error) => {
                    return Err(error.into());
                }
            }
        }
    }

    /// `brk(2)` system call.
    ///
    /// Returns the new break address, even if it fails. This is a documented
    /// behavior of Linux:
    ///
    /// > On failure, the system call returns the current break.
    /// >
    /// > https://man7.org/linux/man-pages/man2/brk.2.html
    pub fn brk(&self, addr: usize) -> usize {
        let mut mutable = self.mutable.lock();
        let brk = mutable.brk;
        if addr < brk.start || addr > brk.end {
            return brk.current;
        }

        // Align the address to the page boundary.
        let new_aligned = align_up(addr, PAGE_SIZE);

        if new_aligned < brk.current_aligned {
            // Free the pages. malloc(3) expects them to be zero-filled when the
            // heap grows again.
            if self
                .unmap_locked(&mut mutable, new_aligned, brk.current_aligned)
                .is_err()
            {
                return brk.current;
            }

            mutable.brk.current = addr;
            mutable.brk.current_aligned = new_aligned;
            return addr;
        }

        if new_aligned == brk.current_aligned {
            // The page is already allocated. Advance the break address and
            // return immediately.
            mutable.brk.current = addr;
            return addr;
        }

        // Allocate pages for the new area.
        let len = new_aligned - brk.current_aligned;
        let attrs = PageAttrs::READ | PageAttrs::WRITE;
        let Ok(vmo) = Vmo::create_zeroed(&self.quota, len) else {
            return brk.current;
        };

        // Map the pages.
        if self
            .vmspace
            .map(&vmo, brk.current_aligned, 0, len, attrs)
            .is_err()
        {
            return brk.current;
        }

        // Record the mapping.
        let mapping = Mapping::new(brk.current_aligned, len, attrs, vmo);
        insert_mapping(&mut mutable.mappings, mapping);

        mutable.brk.current = addr;
        mutable.brk.current_aligned = new_aligned;
        addr
    }

    pub fn fork(&self, root_vmspace: &VmSpace) -> Result<Self, Errno> {
        let vmspace = root_vmspace.try_clone(&self.quota)?;

        let mutable = self.mutable.lock();
        let brk = mutable.brk;
        let mut mappings = Vec::with_capacity(mutable.mappings.len());
        for mapping in &mutable.mappings {
            let (vmo, offset) = match mapping.map_type {
                MapType::Private => {
                    let vmo = mapping
                        .vmo
                        .snapshot(&self.quota, mapping.offset, mapping.len)?;
                    (Arc::new(vmo), 0)
                }
                MapType::Shared { .. } => (mapping.vmo.clone(), mapping.offset),
            };

            vmspace.map(&vmo, mapping.start, offset, mapping.len, mapping.attrs)?;
            mappings.push(Mapping {
                vmo,
                offset,
                ..mapping.clone()
            });
        }

        Ok(Self {
            quota: self.quota.clone(),
            vmspace,
            auxv: self.auxv.clone(),
            exe: self.exe.clone(),
            futexes: Arc::new(FutexTable::new()),
            mutable: Mutex::new(Mutable { mappings, brk }),
        })
    }
}

/// An owned file-to-vmo transfer.
///
/// This struct extracts things from mappings that we need to read and fill a
/// file-backed mapping, so that we don't need to hold the Vm lock.
struct PageFiller {
    vmo: Arc<Vmo>,
    file: Arc<dyn FileLike>,
    file_offset: usize,
    vmo_offset: usize,
    len: usize,
}

impl PageFiller {
    pub fn fill(self) -> Result<(), Errno> {
        // Read the page from the file.
        // TODO: Eliminate this memory copy.
        let mut buf = PageBuffer::alloc()?;
        read_exact(self.file.as_ref(), self.file_offset, &mut buf[..self.len])?;
        buf[self.len..].fill(0);

        // Fill the page with the file data.
        self.vmo.supply(self.vmo_offset, &buf)?;
        Ok(())
    }
}

static PAGE_BUFFER: Mutex<Option<Vec<u8>>> = Mutex::new(None);

struct PageBuffer(Vec<u8>);

impl PageBuffer {
    fn alloc() -> Result<Self, Errno> {
        if let Some(buf) = PAGE_BUFFER.lock().take() {
            return Ok(Self(buf));
        }

        let mut buf = Vec::new();
        if buf.try_reserve_exact(PAGE_SIZE).is_err() {
            return Err(Errno::ENOMEM);
        }

        buf.resize(PAGE_SIZE, 0);
        Ok(Self(buf))
    }
}

impl Deref for PageBuffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for PageBuffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl Drop for PageBuffer {
    fn drop(&mut self) {
        let buf = mem::take(&mut self.0);
        *PAGE_BUFFER.lock() = Some(buf);
    }
}

/// Returns `addr + len`. Returns an error if they are not valid parameters.
///
/// Note: `len` might not be aligned to `PAGE_SIZE`.
fn validate_mapping_range(addr: usize, len: usize) -> Result<usize, Errno> {
    if len == 0 || !is_aligned(addr, PAGE_SIZE) {
        return Err(Errno::EINVAL);
    }

    let Some(aligned_len) = len.checked_next_multiple_of(PAGE_SIZE) else {
        return Err(Errno::EINVAL);
    };

    let Some(end) = addr.checked_add(aligned_len) else {
        return Err(Errno::EINVAL);
    };

    if end > USER_END {
        return Err(Errno::EINVAL);
    }

    Ok(end)
}

fn attrs_from_prot(prot: c_int) -> PageAttrs {
    let mut attrs = PageAttrs::EMPTY;
    if prot & PROT_EXEC != 0 {
        attrs |= PageAttrs::EXEC;
    }

    if prot & PROT_WRITE != 0 {
        attrs |= PageAttrs::WRITE;
    }

    if prot & PROT_READ != 0 {
        attrs |= PageAttrs::READ;
    }

    attrs
}

fn read_exact(file: &dyn FileLike, mut offset: usize, buf: &mut [u8]) -> Result<(), Errno> {
    let mut total = 0;
    while total < buf.len() {
        let mut rest = UserBufMut::from_slice(&mut buf[total..]);
        let n = file.read(Context::System, &mut rest, &mut offset, false)?;
        if n == 0 {
            return Err(Errno::ENOEXEC);
        }

        total += n;
    }

    Ok(())
}

fn read_uninit<T: Copy>(
    file: &dyn FileLike,
    offset: usize,
    buf: &mut MaybeUninit<T>,
) -> Result<T, Errno> {
    let slice = unsafe { slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, size_of::<T>()) };
    read_exact(file, offset, slice)?;
    // SAFETY: read_exact guarantees that the buffer is filled.
    Ok(unsafe { buf.assume_init() })
}

struct LoadedElf {
    entry: usize,
    base: usize,
    phdr: usize,
    phent: usize,
    phnum: usize,
    interp: Option<Vec<u8>>,
}

fn load_elf(
    quota: &Quota,
    vmspace: &VmSpace,
    elf_file: &Arc<dyn FileLike>,
    mappings: &mut Vec<Mapping>,
    dyn_base: usize,
) -> Result<LoadedElf, Errno> {
    let mut ehdr = MaybeUninit::<ftl_elf::Ehdr>::uninit();
    let ehdr = read_uninit(elf_file.as_ref(), 0, &mut ehdr)?;

    let file_size = elf_file.size().map_err(|_| Errno::ENOEXEC)?;
    let phdrs_len = (ehdr.e_phnum as usize)
        .checked_mul(size_of::<ftl_elf::Phdr>())
        .ok_or(Errno::ENOEXEC)?;
    let phdrs_end = (ehdr.e_phoff as usize)
        .checked_add(phdrs_len)
        .ok_or(Errno::ENOEXEC)?;
    if phdrs_end > file_size {
        return Err(Errno::ENOEXEC);
    }

    let mut header_region = vec![0u8; phdrs_end]; // TODO: Use MaybeUninit
    read_exact(elf_file.as_ref(), 0, &mut header_region)?;

    let (etype, base) = if ehdr.e_type == ftl_elf::ET_DYN {
        (ftl_elf::ET_DYN, dyn_base)
    } else {
        (ftl_elf::ET_EXEC, 0)
    };

    let elf = Elf::parse(&header_region, etype).map_err(|_| Errno::ENOEXEC)?;
    let mut phdr_vaddr = 0;
    let mut interp = None;
    for phdr in elf.phdrs {
        if phdr.p_type == PhdrType::Phdr as u32 {
            phdr_vaddr = base + phdr.p_vaddr as usize;
        }

        // Read the interpreter path if present.
        if phdr.p_type == PhdrType::Interp as u32 {
            let len = phdr.p_filesz as usize;
            if len > 512 {
                trace!("too long interpreter path: {}", len);
                return Err(Errno::ENOEXEC);
            }

            let mut path = vec![0u8; len];
            read_exact(elf_file.as_ref(), phdr.p_offset as usize, &mut path)?;
            if path.last() == Some(&0) {
                path.pop();
            }

            interp = Some(path);
        }

        if phdr.p_type != PhdrType::Load as u32 {
            continue;
        }

        let vaddr = base
            .checked_add(phdr.p_vaddr as usize)
            .ok_or(Errno::ENOEXEC)?;
        let region_base = align_down(vaddr, PAGE_SIZE);
        let page_offset = vaddr - region_base;
        let region_len = align_up(page_offset + phdr.p_memsz as usize, PAGE_SIZE);
        let file_len = align_up(page_offset + phdr.p_filesz as usize, PAGE_SIZE);

        // Calculate the offset in the file. Subtract page_offset since the
        // mapping starts at a page boundary (region_base), not p_vaddr.
        let file_offset = (phdr.p_offset as usize)
            .checked_sub(page_offset)
            .ok_or(Errno::ENOEXEC)?;

        let Some(file_offset_end) = (phdr.p_offset as usize).checked_add(phdr.p_filesz as usize)
        else {
            return Err(Errno::ENOEXEC);
        };

        if file_offset_end > file_size {
            return Err(Errno::ENOEXEC);
        }

        // Some binaries lack PT_PHDR. Derive AT_PHDR from the segment mapping
        // the file header so that libc can find the program headers.
        if phdr_vaddr == 0 && phdr.p_offset == 0 {
            phdr_vaddr = vaddr + ehdr.e_phoff as usize;
        }

        if phdr.p_filesz > phdr.p_memsz {
            return Err(Errno::ENOEXEC);
        }

        let attrs = PageAttrs::from_phdr_flags(phdr.p_flags);
        if file_len > 0 {
            let vmo = Vmo::create_user(quota, file_len)?;
            vmspace.map(&vmo, region_base, 0, file_len, attrs)?;
            let mut mapping = Mapping::new(region_base, file_len, attrs, vmo);
            mapping.file = Some(BackingFile {
                file: elf_file.clone(),
                offset: file_offset,
                offset_end: file_offset_end,
            });
            mappings.push(mapping);
        }

        if region_len > file_len {
            // If p_memsz > p_filesz, allocate a zeroed VMO to provide
            // zero-filled pages by kernel, not via user page faults.
            let start = region_base + file_len;
            let size = region_len - file_len;
            let vmo = Vmo::create_zeroed(quota, size)?;
            vmspace.map(&vmo, start, 0, size, attrs)?;
            mappings.push(Mapping::new(start, size, attrs, vmo));
        }
    }

    Ok(LoadedElf {
        entry: base + elf.ehdr.e_entry as usize,
        base,
        phdr: phdr_vaddr,
        phent: elf.ehdr.e_phentsize as usize,
        phnum: elf.ehdr.e_phnum as usize,
        interp,
    })
}

fn prepare_stack(
    stack: &Vmo,
    sp_bottom: usize,
    stack_size: usize,
    execfn: &[u8],
    argv: &[&[u8]],
    envp: &[&[u8]],
    elf: &LoadedElf,
    interp: Option<&LoadedElf>,
) -> Result<(usize, Arc<[u8]>), Errno> {
    let mut words = Vec::new();

    // argc
    words.push(argv.len());

    // The total size of argv and envp strings.
    let mut strings_len = execfn.len() + 1;
    for strings in [argv, envp] {
        for s in strings {
            strings_len += s.len() + 1;
        }
    }

    // Reject too long argv / envp / auxv.
    let pointers_len = (argv.len() + envp.len()) * size_of::<usize>();
    if strings_len + pointers_len > stack_size / 2 {
        return Err(Errno::E2BIG);
    }

    // Write argv and envp strings to the stack.
    let args_offset = stack_size
        .checked_sub(strings_len + AT_RANDOM_LEN)
        .ok_or(Errno::ENOMEM)?;
    let mut offset = args_offset;
    for strings in [argv, envp] {
        for s in strings {
            stack.write_all(offset, s)?;
            words.push(sp_bottom + offset);
            offset += s.len();
            stack.write_all(offset, &[0])?;
            offset += 1;
        }
        words.push(0); // NULL (terminator)
    }

    // The path for AT_EXECFN.
    let execfn_addr = sp_bottom + offset;
    stack.write_all(offset, execfn)?;
    offset += execfn.len();
    stack.write_all(offset, &[0])?;
    offset += 1;

    // Read random bytes for AT_RANDOM.
    let mut random = [0u8; AT_RANDOM_LEN];
    ftl::random::read(&mut random)?;
    stack.write_all(offset, &random)?;
    let random_addr = sp_bottom + offset;

    // auxv
    let auxv_start = words.len();
    words.extend([AT_PHDR, elf.phdr]);
    words.extend([AT_PHENT, elf.phent]);
    words.extend([AT_PHNUM, elf.phnum]);
    words.extend([AT_PAGESZ, PAGE_SIZE]);
    words.extend([AT_RANDOM, random_addr]);
    words.extend([AT_ENTRY, elf.entry]);
    words.extend([AT_EXECFN, execfn_addr]);

    // We don't implement the concept of user/group. Everything runs as root.
    words.extend([AT_UID, 0]);
    words.extend([AT_EUID, 0]);
    words.extend([AT_GID, 0]);
    words.extend([AT_EGID, 0]);

    if let Some(interp) = interp {
        words.extend([AT_BASE, interp.base]);
    }

    words.extend([0, 0]); // AT_NULL

    let mut auxv = Vec::new();
    for word in &words[auxv_start..] {
        auxv.extend_from_slice(&word.to_ne_bytes());
    }

    // Align to 16 bytes (x64 ABI requirement).
    let len = words.len() * size_of::<usize>();
    let sp_offset = align_down(args_offset.checked_sub(len).ok_or(Errno::ENOMEM)?, 16);

    // Copy argc, argv/envp pointers, and auxv.
    let bytes = unsafe { slice::from_raw_parts(words.as_ptr().cast(), len) };
    stack.write_all(sp_offset, bytes)?;
    Ok((sp_bottom + sp_offset, auxv.into()))
}
