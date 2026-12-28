use core::fmt;
use core::mem::MaybeUninit;
use core::mem::size_of;
use core::slice;

use ftl_types::error::ErrorCode;
use ftl_utils::alignment::is_aligned;

use crate::arch::USER_ADDR_END;
use crate::arch::usercopy_read;
use crate::arch::usercopy_write;

/// A physical memory address.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct PAddr(usize);

impl PAddr {
    pub const fn new(addr: usize) -> Self {
        Self(addr)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub const fn is_aligned(self, alignment: usize) -> bool {
        is_aligned(self.0, alignment)
    }
}

impl fmt::Debug for PAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if cfg!(target_pointer_width = "64") {
            write!(f, "0x{:016x}", self.0)
        } else {
            write!(f, "0x{:08x}", self.0)
        }
    }
}

impl fmt::Display for PAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// A kernel virtual address.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct VAddr(usize);

impl VAddr {
    pub const fn new(addr: usize) -> Self {
        Self(addr)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub const fn as_ptr<T>(self) -> *const T {
        self.0 as *const T
    }

    pub const fn as_mut_ptr<T>(self) -> *mut T {
        self.0 as *mut T
    }

    pub const fn add(self, offset: usize) -> Option<Self> {
        match self.0.checked_add(offset) {
            Some(addr) => Some(Self(addr)),
            None => None,
        }
    }
}

impl fmt::Debug for VAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if cfg!(target_pointer_width = "64") {
            write!(f, "0x{:016x}", self.0)
        } else {
            write!(f, "0x{:08x}", self.0)
        }
    }
}

impl fmt::Display for VAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// A user virtual address.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct UAddr(usize);

impl UAddr {
    pub const fn new(addr: usize) -> Self {
        Self(addr)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub const fn add(self, offset: usize) -> Option<Self> {
        match self.0.checked_add(offset) {
            Some(addr) => Some(Self(addr)),
            None => None,
        }
    }

    pub fn is_aligned_to(self, alignment: usize) -> bool {
        is_aligned(self.0, alignment)
    }
}

impl fmt::Debug for UAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if cfg!(target_pointer_width = "64") {
            write!(f, "0x{:016x}", self.0)
        } else {
            write!(f, "0x{:08x}", self.0)
        }
    }
}

impl fmt::Display for UAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Clone, Copy)]
pub struct USlice {
    addr: UAddr,
    end: UAddr,
}

impl USlice {
    pub const fn new(addr: UAddr, len: usize) -> Result<Self, ErrorCode> {
        let Some(end) = addr.add(len) else {
            return Err(ErrorCode::InvalidArg);
        };

        if end.as_usize() > USER_ADDR_END {
            return Err(ErrorCode::InvalidUserAddr);
        }

        Ok(Self { addr, end })
    }

    pub const fn len(self) -> usize {
        self.end.as_usize() - self.addr.as_usize()
    }

    pub fn subslice(self, start: usize, len: usize) -> Result<Self, ErrorCode> {
        let Some(new_start) = self.addr.add(start) else {
            return Err(ErrorCode::OutOfBounds);
        };
        let Some(new_end) = new_start.add(len) else {
            return Err(ErrorCode::OutOfBounds);
        };

        if new_end.as_usize() > self.end.as_usize() {
            return Err(ErrorCode::OutOfBounds);
        }

        Ok(Self {
            addr: new_start,
            end: new_end,
        })
    }

    pub fn read_bytes(self, dst: &mut [u8]) -> Result<(), ErrorCode> {
        // SAFETY: &mut [u8] is a non-null pointer and carries the length.
        unsafe { self.do_read(dst.as_mut_ptr(), dst.len()) }
    }

    /// Reads bytes into the given uninitialized buffer, and returns the filled
    /// slice.
    pub fn read_bytes_uninit(self, dst: &mut [MaybeUninit<u8>]) -> Result<&mut [u8], ErrorCode> {
        // SAFETY: &mut [MaybeUninit<u8>] points to valid uninitialized bytes.
        unsafe { self.do_read(dst.as_mut_ptr().cast(), dst.len())? };

        // SAFETY: `do_read` has filled all bytes.
        Ok(unsafe { dst.assume_init_mut() })
    }

    pub fn write_bytes(self, src: &[u8]) -> Result<(), ErrorCode> {
        if src.len() != self.len() {
            return Err(ErrorCode::InvalidArg);
        }

        // Write until the end of the user slice, or the usercopy fails due to
        // a page fault.
        let mut n = 0;
        while n < src.len() {
            let rest = &src[n..];
            let dst = self.subslice(n, rest.len())?;
            n += unsafe { usercopy_write(rest.as_ptr(), dst.addr, rest.len())? };
        }

        Ok(())
    }

    pub fn write<T: Copy>(self, src: T) -> Result<(), ErrorCode> {
        // TODO: Should we introduce a trait to explicitly mark the type as
        //       user-copyable?
        let bytes = unsafe { slice::from_raw_parts(&src as *const T as *const u8, size_of::<T>()) };
        self.write_bytes(bytes)
    }

    /// Reads the user address into a kernel's uninitialized buffer.
    ///
    /// # Safety
    ///
    /// The user slice must be a valid representation of `T`.
    ///
    /// TODO: Should we introduce a trait to explicitly mark the type as
    ///       user-copyable?
    pub unsafe fn read_uninit<T>(self, dst: &mut MaybeUninit<T>) -> Result<&mut T, ErrorCode> {
        // SAFETY: The caller must ensure that it is safe to copy.
        unsafe { self.do_read(dst.as_mut_ptr().cast(), size_of::<T>())? };
        Ok(unsafe { dst.assume_init_mut() })
    }

    /// Reads the user address into a kernel buffer.
    ///
    /// # Safety
    ///
    /// - `ptr` must be a non-null pointer.
    /// - The buffer must be at least `len` bytes long.
    pub unsafe fn do_read(self, ptr: *mut u8, len: usize) -> Result<(), ErrorCode> {
        if len != self.len() {
            return Err(ErrorCode::InvalidArg);
        }

        unsafe { usercopy_read(self.addr, ptr, len) }
    }

    /// Writes the kernel buffer into the user address.
    ///
    /// # Safety
    ///
    /// - `ptr` must be a non-null pointer.
    /// - The buffer must be at least `len` bytes long.
    pub unsafe fn do_write(self, ptr: *const u8, len: usize) -> Result<usize, ErrorCode> {
        if len != self.len() {
            return Err(ErrorCode::InvalidArg);
        }

        unsafe { usercopy_write(ptr, self.addr, len) }
    }
}
