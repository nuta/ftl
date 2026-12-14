#![no_std]

use ftl_arrayvec::ArrayVec;
use ftl_utils::alignment::is_aligned;
use ftl_utils::spinlock::SpinLock;

use crate::bitmap::Bitmap;

mod bitmap;

const NUM_REGIONS_MAX: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum AddRegionError {
    PointerNull,
    OutOfBounds,
    NotAligned,
    TooManyRegions,
    TooShort,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FreeError {
    NotFound,
    NotAligned,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AllocError {
    NoMemory,
}

struct Region {
    bitmap: Bitmap,
    paddr_start: usize,
    paddr_end: usize,
    num_pages: usize,
}

impl Region {
    pub fn allocate(&mut self, page_size: usize, n: usize) -> Result<usize, AllocError> {
        if n == 0 || n > self.num_pages {
            return Err(AllocError::NoMemory);
        }

        let Some(range) = self.bitmap.find_zeros(n) else {
            return Err(AllocError::NoMemory);
        };

        // Mark the pages as allocated.
        let start = range.start;
        self.bitmap.set(range);
        Ok(self.paddr_start + start * page_size)
    }

    fn contains_paddr(&self, paddr: usize) -> bool {
        self.paddr_start <= paddr && paddr < self.paddr_end
    }

    pub fn free(&mut self, page_size: usize, paddr: usize, n: usize) -> Result<(), FreeError> {
        if !self.contains_paddr(paddr) {
            return Err(FreeError::NotFound);
        }

        // Mark the pages as free.
        let i = (paddr - self.paddr_start) / page_size;
        if n == 0 || n > self.num_pages - i {
            return Err(FreeError::NotFound);
        }

        self.bitmap.clear(i..i + n);
        Ok(())
    }
}

pub struct BitmapAllocator {
    regions: SpinLock<ArrayVec<Region, NUM_REGIONS_MAX>>,
    page_size: usize,
}

impl BitmapAllocator {
    pub const fn new(page_size: usize) -> Self {
        assert!(page_size.is_power_of_two());

        Self {
            regions: SpinLock::new(ArrayVec::new()),
            page_size,
        }
    }

    pub unsafe fn add_chunk(
        &self,
        ptr: *mut u8,
        paddr: usize,
        len: usize,
    ) -> Result<(), AddRegionError> {
        if ptr.is_null() {
            return Err(AddRegionError::PointerNull);
        }

        let Some(paddr_end) = paddr.checked_add(len) else {
            return Err(AddRegionError::OutOfBounds);
        };

        if !is_aligned(paddr, self.page_size) {
            return Err(AddRegionError::NotAligned);
        }

        if !is_aligned(len, self.page_size) {
            return Err(AddRegionError::NotAligned);
        }

        let total_pages = len / self.page_size;
        let bitmap_len = total_pages.div_ceil(64) * size_of::<u64>();
        let bitmap_pages = bitmap_len.div_ceil(self.page_size);
        if total_pages <= bitmap_pages {
            // The region is too short to reserve space for the bitmap.
            return Err(AddRegionError::TooShort);
        }

        let mut regions = self.regions.lock();
        if regions.len() >= NUM_REGIONS_MAX {
            return Err(AddRegionError::TooManyRegions);
        }

        let num_pages = total_pages - bitmap_pages;
        let bitmap = unsafe { Bitmap::new(ptr.cast(), num_pages) };
        let region = Region {
            bitmap,
            paddr_start: paddr + bitmap_pages * self.page_size,
            paddr_end,
            num_pages,
        };

        if regions.try_push(region).is_err() {
            return Err(AddRegionError::TooManyRegions);
        }

        Ok(())
    }

    pub unsafe fn alloc(&self, n: usize) -> Result<usize, AllocError> {
        let mut regions = self.regions.lock();
        for region in regions.iter_mut() {
            if let Ok(paddr) = region.allocate(self.page_size, n) {
                return Ok(paddr);
            }
        }

        Err(AllocError::NoMemory)
    }

    pub unsafe fn free(&self, paddr: usize, num_pages: usize) -> Result<(), FreeError> {
        if !is_aligned(paddr, self.page_size) {
            return Err(FreeError::NotAligned);
        }

        let mut regions = self.regions.lock();
        for region in regions.iter_mut() {
            match region.free(self.page_size, paddr, num_pages) {
                Ok(()) => return Ok(()),
                Err(FreeError::NotFound) => continue,
                Err(err) => return Err(err),
            }
        }

        Err(FreeError::NotFound)
    }
}
