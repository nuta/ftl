use core::arch::asm;
use core::ops::Range;

use ftl_types::error::ErrorCode;
use ftl_types::vmspace::PageAttrs;
use ftl_utils::alignment::align_down;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::address::PAddr;
use crate::address::UAddr;
use crate::address::VAddr;
use crate::memory::PAGE_ALLOCATOR;
use crate::memory::PageType;
use crate::quota::Charge;
use crate::quota::MemoryQuota;
use crate::quota::Quota;
use crate::shared_ref::SharedRef;

pub const MIN_PAGE_SIZE: usize = 4096;
pub const KERNEL_BASE: usize = 0xffff_0000_0000_0000;
pub const USER_ADDR_END: usize = 0x0001_0000_0000_0000;

const ENTRIES_PER_TABLE: usize = 512;
const GIGA_PAGE_SIZE: usize = 1024 * 1024 * 1024;
const DIRECT_MAP_SIZE: usize = 8 * GIGA_PAGE_SIZE;
pub const DIRECT_MAP_END: PAddr = PAddr::new(DIRECT_MAP_SIZE);

const PTE_V: u64 = 1 << 0;
/// The entry points to a table.
const PTE_TABLE: u64 = 1 << 1;
/// The device memory attribute (Device-nGnRnE in MAIR_EL1).
const PTE_ATTR_DEVICE: u64 = 1 << 2; // AttrIndx = 1
/// User (EL0) access.
const PTE_U: u64 = 1 << 6;
/// Read-only. Unlike x64, writable by default.
const PTE_RO: u64 = 1 << 7;
/// Inner shareable. A cache attribute: CPUs keep their caches coherent for
/// the page. Without this, other CPUs may see stale data.
const PTE_SH: u64 = 0b11 << 8;
/// Access flag.
const PTE_AF: u64 = 1 << 10;
/// Non-executable in EL1.
const PTE_PXN: u64 = 1 << 53;
/// Non-executable in EL0.
const PTE_UXN: u64 = 1 << 54;

/// The boot-time L0 table. The boot code will populate this.
pub(super) static mut BOOT_L0: Table = Table([Pte(0); ENTRIES_PER_TABLE]);

/// The boot-time L1 table.
pub(super) static BOOT_L1: Table = {
    let mut l1 = Table([Pte(0); ENTRIES_PER_TABLE]);

    // Map the first 1GiB as device memory for QEMU machine.
    // FIXME: Read the device tree instead.
    l1.0[0] = Pte::new(
        PAddr::new(0),
        PTE_V | PTE_AF | PTE_ATTR_DEVICE | PTE_PXN | PTE_UXN,
    );

    // Map the rest of the first 8GiB of physical memory. RAM starts at 1GiB
    // in QEMU virt machine.
    //
    // FIXME: Read the device tree instead.
    let mut i = 1;
    while i < DIRECT_MAP_SIZE / GIGA_PAGE_SIZE {
        l1.0[i] = Pte::new(
            PAddr::new(i * GIGA_PAGE_SIZE),
            PTE_V | PTE_AF | PTE_SH | PTE_UXN,
        );
        i += 1;
    }

    l1
};

/// An empty L0 table, for TTBR0 when no user VM space is active.
#[unsafe(link_section = ".bss.empty_l0")]
static EMPTY_L0: Table = Table([Pte(0); ENTRIES_PER_TABLE]);

/// A page table, at any level (L0, L1, L2, L3).
#[repr(align(4096))]
pub(super) struct Table([Pte; ENTRIES_PER_TABLE]);

/// A page table entry.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
struct Pte(u64);

impl Pte {
    const fn new(paddr: PAddr, flags: u64) -> Self {
        debug_assert!(paddr.is_aligned(4096));

        Self(paddr.as_usize() as u64 | flags)
    }

    const fn is_present(self) -> bool {
        self.0 & PTE_V != 0
    }

    const fn is_table(self) -> bool {
        self.0 & PTE_TABLE != 0
    }

    const fn paddr(self) -> PAddr {
        let paddr = self.0 & 0x0000_ffff_ffff_f000;
        PAddr::new(paddr as usize)
    }
}

pub fn paddr2vaddr(paddr: PAddr) -> VAddr {
    VAddr::new(paddr.as_usize() | KERNEL_BASE)
}

pub fn vaddr2paddr(vaddr: VAddr) -> PAddr {
    PAddr::new(vaddr.as_usize() & !KERNEL_BASE)
}

fn paddr_to_table_mut(paddr: PAddr) -> &'static mut Table {
    let vaddr: VAddr = paddr2vaddr(paddr);
    unsafe { &mut *(vaddr.as_usize() as *mut Table) }
}

fn alloc_table(charge: &mut Charge<MemoryQuota>) -> Result<PAddr, ErrorCode> {
    charge.charge_with(MIN_PAGE_SIZE, || {
        PAGE_ALLOCATOR
            .alloc(MIN_PAGE_SIZE, PageType::Zeroed)
            .ok_or(ErrorCode::OutOfMemory)
    })
}

fn write_pte(entry: &mut Pte, pte: Pte) {
    // MMU in other CPUs read the page table anytime. Make prior writes, such
    // as zeroing the new intermediate table, visible to other CPUs.
    unsafe {
        asm!("dmb ishst", options(nostack, preserves_flags));
    }

    *entry = pte;
}

fn ensure_next_table<'a>(
    charge: &mut Charge<MemoryQuota>,
    table: &'a mut Table,
    index: usize,
) -> Result<&'a mut Table, ErrorCode> {
    let entry = &mut table.0[index];
    let next_table_paddr = if !entry.is_present() {
        let paddr = alloc_table(charge)?;
        write_pte(entry, Pte::new(paddr, PTE_V | PTE_TABLE));
        paddr
    } else {
        if !entry.is_table() {
            return Err(ErrorCode::Unsupported);
        }

        entry.paddr()
    };

    Ok(paddr_to_table_mut(next_table_paddr))
}

fn get_next_table(table: &mut Table, index: usize) -> Result<&mut Table, ErrorCode> {
    let entry = table.0[index];
    if !entry.is_present() {
        return Err(ErrorCode::NotFound);
    }
    if !entry.is_table() {
        return Err(ErrorCode::Unsupported);
    }

    Ok(paddr_to_table_mut(entry.paddr()))
}

fn flush_tlb_page(uaddr: usize) {
    unsafe {
        asm!(
            // Wait until prior stores to the page table are visible to other
            // CPUs.
            "dsb ishst",

            // Flush TLB, including all other CPUs (TLB shootdown).
            "tlbi vaae1is, {}",

            // Wait for the invalidation to complete.
            "dsb ish",

            // Invalidate the instruction cache in this CPU to read the latest
            // page table entries.
            "isb",

            in(reg) uaddr >> 12,
            options(nostack, preserves_flags)
        );
    }
}

fn flush_tlb_all() {
    unsafe {
        asm!(
            "dsb ishst",
            "tlbi vmalle1is",
            "dsb ish",
            "isb",
            options(nostack, preserves_flags)
        );
    }
}

fn get_data_cache_line_size() -> usize {
    let ctr: u64;
    unsafe {
        asm!("mrs {}, ctr_el0", out(reg) ctr);
    }

    let dminline = (ctr >> 16) & 0xf; // CTR_EL0.DminLine
    let words_per_line = 1 << dminline;
    let line_size = words_per_line * 4;
    line_size as usize
}

/// Synchronizes the instruction and data caches for the page.
///
/// Otherwise, the CPU may execute stale instructions. For more details, read:
///
/// <https://developer.arm.com/community/arm-community-blogs/b/architectures-and-processors-blog/posts/caches-self-modifying-code-implementing-clear-cache>
fn sync_icache(paddr: PAddr) {
    // Clean the data cache.
    let line_size = get_data_cache_line_size();
    let start = paddr2vaddr(paddr).as_usize();
    for addr in (start..start + MIN_PAGE_SIZE).step_by(line_size) {
        unsafe {
            asm!("dc cvau, {}", in(reg) addr, options(nostack, preserves_flags));
        }
    }

    // Wait for the clean to complete.
    unsafe {
        asm!("dsb ish", options(nostack, preserves_flags));
    }

    // Invalidate the instruction cache.
    unsafe {
        asm!("ic ialluis", options(nostack, preserves_flags));
    }

    // Wait for the invalidate to complete, and discard instructions already
    // fetched.
    unsafe {
        asm!("dsb ish", "isb", options(nostack, preserves_flags));
    }
}

/// Returns the offset to the next page to unmap.
fn unmap_page(l0: &mut Table, uaddr: usize) -> Result<usize, ErrorCode> {
    let l1 = match get_next_table(l0, l0_index(uaddr)) {
        Ok(table) => table,
        Err(ErrorCode::NotFound) => return Ok(1 << 39),
        Err(err) => return Err(err),
    };

    let l2 = match get_next_table(l1, l1_index(uaddr)) {
        Ok(table) => table,
        Err(ErrorCode::NotFound) => return Ok(1 << 30),
        Err(err) => return Err(err),
    };

    let l3 = match get_next_table(l2, l2_index(uaddr)) {
        Ok(table) => table,
        Err(ErrorCode::NotFound) => return Ok(1 << 21),
        Err(err) => return Err(err),
    };

    let entry = &mut l3.0[l3_index(uaddr)];
    if !entry.is_present() {
        return Ok(MIN_PAGE_SIZE);
    }

    *entry = Pte(0);
    flush_tlb_page(uaddr);
    Ok(MIN_PAGE_SIZE)
}

const fn l0_index(vaddr: usize) -> usize {
    (vaddr >> 39) & 0x1ff
}

const fn l1_index(vaddr: usize) -> usize {
    (vaddr >> 30) & 0x1ff
}

const fn l2_index(vaddr: usize) -> usize {
    (vaddr >> 21) & 0x1ff
}

const fn l3_index(vaddr: usize) -> usize {
    (vaddr >> 12) & 0x1ff
}

struct Mutable {
    l0: VAddr,
    charge: Charge<MemoryQuota>,
}

pub struct VmSpace {
    mutable: SpinLock<Mutable>,
    ttbr0: u64,
}

fn read_ttbr0() -> u64 {
    let ttbr0: u64;
    unsafe {
        asm!("mrs {}, ttbr0_el1", out(reg) ttbr0);
    }
    ttbr0
}

fn write_ttbr0(ttbr0: u64) {
    unsafe {
        asm!(
            "msr ttbr0_el1, {}",
            "isb",
            // We don't use ASIDs. Flush all TLB entries.
            "tlbi vmalle1",
            "dsb nsh",
            "isb",
            in(reg) ttbr0,
            options(nostack, preserves_flags)
        );
    }
}

/// Switches TTBR0 to the empty table, i.e. unmaps all user pages.
pub(super) fn switch_to_kernel() {
    let vaddr = VAddr::new(&raw const EMPTY_L0 as usize);
    write_ttbr0(vaddr2paddr(vaddr).as_usize() as u64);
}

impl Drop for VmSpace {
    fn drop(&mut self) {
        let current_ttbr0 = read_ttbr0();
        if current_ttbr0 == self.ttbr0 {
            // This CPU is still using this VM space. Switch to the empty one
            // before freeing the space.
            switch_to_kernel();
        }

        unsafe { free_table(PAddr::new(self.ttbr0 as usize), 0) };
    }
}

unsafe fn free_table(paddr: PAddr, level: usize) {
    // Free child tables first.
    if level < 3 {
        let table = paddr_to_table_mut(paddr);
        for pte in &table.0[..] {
            if pte.is_present() && pte.is_table() {
                unsafe { free_table(pte.paddr(), level + 1) };
            }
        }
    }

    // Free this page.
    unsafe { PAGE_ALLOCATOR.free(paddr, MIN_PAGE_SIZE) };
}

impl VmSpace {
    pub fn new(quota: SharedRef<Quota>) -> Result<Self, ErrorCode> {
        let mut charge = Charge::new(quota);
        let l0_paddr = alloc_table(&mut charge)?;
        Ok(Self {
            ttbr0: l0_paddr.as_usize() as u64,
            mutable: SpinLock::new(Mutable {
                l0: paddr2vaddr(l0_paddr),
                charge,
            }),
        })
    }

    pub fn switch(&self) {
        if read_ttbr0() == self.ttbr0 {
            return;
        }

        write_ttbr0(self.ttbr0);
    }

    pub fn flush_tlb(&self, uaddr: UAddr, len: usize) {
        if len > 64 * MIN_PAGE_SIZE {
            // Too many pages to flush one by one. Flush the whole TLB instead.
            flush_tlb_all();
            return;
        }

        let start = uaddr.as_usize();
        let end = start.saturating_add(len);
        let mut addr = start;
        while addr < end {
            flush_tlb_page(addr);
            addr += MIN_PAGE_SIZE;
        }
    }

    pub fn map(
        &self,
        uaddr: UAddr,
        paddr: PAddr,
        len: usize,
        attrs: PageAttrs,
    ) -> Result<(), ErrorCode> {
        let uaddr = uaddr.as_usize();

        if !is_aligned(uaddr, MIN_PAGE_SIZE)
            || !paddr.is_aligned(MIN_PAGE_SIZE)
            || !is_aligned(len, MIN_PAGE_SIZE)
        {
            return Err(ErrorCode::NotAligned);
        }

        let mut mutable = self.mutable.lock();
        let l0 = unsafe { &mut *(mutable.l0.as_usize() as *mut Table) };
        let l1 = ensure_next_table(&mut mutable.charge, l0, l0_index(uaddr))?;
        let l2 = ensure_next_table(&mut mutable.charge, l1, l1_index(uaddr))?;
        let l3 = ensure_next_table(&mut mutable.charge, l2, l2_index(uaddr))?;
        let entry = &mut l3.0[l3_index(uaddr)];

        if entry.is_present() {
            return Err(ErrorCode::AlreadyMapped);
        }

        // Translate the page attributes into page table entry flags.
        let mut flags = PTE_V | PTE_TABLE | PTE_AF | PTE_SH | PTE_U | PTE_PXN;
        if !attrs.contains(PageAttrs::WRITE) {
            flags |= PTE_RO;
        }

        if attrs.contains(PageAttrs::EXEC) {
            sync_icache(paddr);
        } else {
            flags |= PTE_UXN;
        }

        write_pte(entry, Pte::new(paddr, flags));
        flush_tlb_page(uaddr);
        Ok(())
    }

    pub fn unmap(&self, uaddr: UAddr, len: usize) -> Result<(), ErrorCode> {
        let start = uaddr.as_usize();
        if !is_aligned(start, MIN_PAGE_SIZE) || !is_aligned(len, MIN_PAGE_SIZE) {
            return Err(ErrorCode::NotAligned);
        }

        let end = start.checked_add(len).ok_or(ErrorCode::OutOfBounds)?;
        let mutable = self.mutable.lock();
        let l0 = unsafe { &mut *(mutable.l0.as_usize() as *mut Table) };

        let mut addr = start;
        while addr < end {
            let size = unmap_page(l0, addr)?;
            addr = align_down(addr, size) + size;
        }

        Ok(())
    }
}

unsafe extern "C" {
    static __kernel_memory: u8;
    static __kernel_memory_end: u8;
}

pub(super) fn get_kernel_reserved_range() -> Range<PAddr> {
    let start = VAddr::new(&raw const __kernel_memory as usize);
    let end = VAddr::new(&raw const __kernel_memory_end as usize);
    let start_paddr = vaddr2paddr(start);
    let end_paddr = vaddr2paddr(end);
    start_paddr..end_paddr
}
