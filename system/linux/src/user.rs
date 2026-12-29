use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cmp::min;
use core::marker::PhantomData;
use core::mem::MaybeUninit;

use ftl::vmo::Vmo;
use ftl_types::error::ErrorCode;
use ftl_utils::uninit_buf::UninitBuf;
use ftl_utils::uninit_buf::UninitCursor;

use crate::arch::trigger_read_fault;
use crate::arch::trigger_write_fault;
use crate::arch::usercopy;
use crate::arch::usercopy_cstr;
use crate::types::errno::Errno;
use crate::types::limits::IOV_MAX;
use crate::types::limits::PATH_MAX;
use crate::types::sys::uio::IoVec;
use crate::vm::PAGE_SIZE;
use crate::vm::USER_END;

/// A marker trait for plain old data types.
///
/// # Safety
///
/// The type must be compatible with the type in C, in bitwise representation.
pub unsafe trait Pod {}

// A few common types that are trivially copyable.
unsafe impl Pod for u8 {}
unsafe impl Pod for u32 {}
unsafe impl Pod for u64 {}
unsafe impl Pod for i32 {}
unsafe impl Pod for i64 {}
unsafe impl Pod for isize {}
unsafe impl Pod for usize {}
unsafe impl<T: Pod, const N: usize> Pod for [T; N] {}

/// Checks if `[addr, addr + len)` is a valid range in the user address space.
///
/// # This is not a security check
///
/// Since our Linux system is just a library (unless we support Intel MPK in
/// the future), applications can access the system data anyway, and it is not
/// a security concern in FTL's design.
///
/// Rather, this is for better Linux compatibility to return EFAULT for invalid
/// addresses.
fn check_uaddr_range(addr: usize, len: usize) -> Result<(), Errno> {
    if len == 0 {
        return Ok(());
    }

    let Some(end) = addr.checked_add(len) else {
        return Err(Errno::EFAULT);
    };

    if addr < PAGE_SIZE || end > USER_END {
        return Err(Errno::EFAULT);
    }

    Ok(())
}

unsafe fn copy_from_user(dst: *mut u8, src: usize, len: usize) -> Result<(), Errno> {
    let mut copied = 0;
    loop {
        copied += unsafe { usercopy(dst.add(copied), (src + copied) as *const u8, len - copied) };
        if copied == len {
            return Ok(());
        }

        trigger_read_fault(src + copied)?;
    }
}

unsafe fn copy_to_user(dst: usize, src: *const u8, len: usize) -> Result<(), Errno> {
    let mut copied = 0;
    loop {
        copied += unsafe { usercopy((dst + copied) as *mut u8, src.add(copied), len - copied) };
        if copied == len {
            return Ok(());
        }

        trigger_write_fault(dst + copied)?;
    }
}

pub enum Copied {
    All(usize),
    UntilFault(usize),
}

/// A pointer to a user address space.
#[derive(Clone, Copy)]
pub struct UserPtr<T> {
    addr: usize,
    _pd: PhantomData<*mut T>,
}

impl<T> UserPtr<T> {
    pub const fn new(addr: usize) -> Self {
        Self {
            addr,
            _pd: PhantomData,
        }
    }

    pub const fn addr(&self) -> usize {
        self.addr
    }

    pub const fn is_null(&self) -> bool {
        self.addr == 0
    }

    pub const fn is_aligned(&self) -> bool {
        self.addr.is_multiple_of(align_of::<T>())
    }

    pub fn add(&self, index: usize) -> Result<Self, Errno> {
        let Some(offset) = index.checked_mul(size_of::<T>()) else {
            return Err(Errno::EFAULT);
        };

        let Some(addr) = self.addr.checked_add(offset) else {
            return Err(Errno::EFAULT);
        };

        Ok(Self::new(addr))
    }
}

impl<T: Pod> UserPtr<T> {
    /// Reads the value from the pointer.
    pub fn read(&self) -> Result<T, Errno> {
        check_uaddr_range(self.addr, size_of::<T>())?;
        let mut value = MaybeUninit::<T>::uninit();
        let dst = value.as_mut_ptr().cast::<u8>();
        unsafe { copy_from_user(dst, self.addr, size_of::<T>())? };
        Ok(unsafe { value.assume_init() })
    }

    /// Writes the value to the pointer.
    pub fn write(&self, value: &T) -> Result<(), Errno> {
        self.write_partially(value, size_of::<T>())
    }

    /// Writes the value to the pointer, up to `len` bytes.
    pub fn write_partially(&self, value: &T, len: usize) -> Result<(), Errno> {
        let len = min(len, size_of::<T>());
        check_uaddr_range(self.addr, len)?;
        let src = (value as *const T).cast::<u8>();
        unsafe { copy_to_user(self.addr, src, len) }
    }
}

/// A slice of the user address space.
#[derive(Clone, Copy)]
pub struct UserSlice<T> {
    addr: usize,
    len: usize,
    _pd: PhantomData<*mut T>,
}

impl<T> UserSlice<T> {
    pub fn new(addr: usize, len: usize) -> Result<Self, Errno> {
        let Some(byte_len) = len.checked_mul(size_of::<T>()) else {
            return Err(Errno::EFAULT);
        };

        check_uaddr_range(addr, byte_len)?;
        Ok(Self {
            addr,
            len,
            _pd: PhantomData,
        })
    }

    const fn empty() -> Self {
        Self {
            addr: 0,
            len: 0,
            _pd: PhantomData,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Splits the slice at the given index.
    fn split_at(&self, mid: usize) -> (Self, Self) {
        let left = Self {
            addr: self.addr,
            len: mid,
            _pd: PhantomData,
        };

        let right = Self {
            addr: self.addr + mid * size_of::<T>(),
            len: self.len - mid,
            _pd: PhantomData,
        };

        (left, right)
    }
}

impl<T: Pod> UserSlice<T> {
    pub fn write(&self, src: &[T]) -> Result<(), Errno> {
        if src.len() > self.len {
            return Err(Errno::EFAULT);
        }

        let src_ptr = src.as_ptr().cast::<u8>();
        unsafe { copy_to_user(self.addr, src_ptr, size_of_val(src)) }
    }

    pub fn read_to_vec(&self) -> Result<Vec<T>, Errno> {
        let mut vec = Vec::<T>::with_capacity(self.len);
        let dst = vec.as_mut_ptr().cast::<u8>();
        unsafe {
            copy_from_user(dst, self.addr, self.len * size_of::<T>())?;
            vec.set_len(self.len);
        }

        Ok(vec)
    }
}

impl UserSlice<u8> {
    fn try_read(&self, dst: &mut [MaybeUninit<u8>]) -> usize {
        let len = min(dst.len(), self.len);
        unsafe { usercopy(dst.as_mut_ptr().cast(), self.addr as *const u8, len) }
    }

    fn try_write(&self, src: &[u8]) -> usize {
        let len = min(src.len(), self.len);
        unsafe { usercopy(self.addr as *mut u8, src.as_ptr(), len) }
    }

    /// Reads the byte slice as a plain old data type.
    pub fn read_as<T: Pod>(&self) -> Result<T, Errno> {
        if self.len < size_of::<T>() {
            return Err(Errno::EINVAL);
        }

        UserPtr::<T>::new(self.addr).read()
    }
}

/// What [`UserCStr::do_read`] does when the string is too long.
enum TooLong {
    Error,
    Truncate,
}

/// A NUL-terminated string in the user address space.
#[derive(Clone, Copy)]
pub struct UserCStr(UserPtr<u8>);

impl UserCStr {
    pub const fn new(addr: usize) -> Self {
        Self(UserPtr::new(addr))
    }

    pub const fn is_null(&self) -> bool {
        self.0.is_null()
    }

    /// Reads the string into a vector up to `max_len` bytes (excluding `\0`).
    pub fn read(&self, max_len: usize) -> Result<Vec<u8>, Errno> {
        self.do_read(max_len, TooLong::Error)
    }

    /// Same as [`UserCStr::read`], but silently truncates the string to
    /// `max_len` bytes. The returned string is not NUL-terminated.
    pub fn read_truncated(&self, max_len: usize) -> Result<Vec<u8>, Errno> {
        self.do_read(max_len, TooLong::Truncate)
    }

    fn do_read(&self, max_len: usize, too_long: TooLong) -> Result<Vec<u8>, Errno> {
        let addr = self.0.addr();
        if !(PAGE_SIZE..USER_END).contains(&addr) {
            return Err(Errno::EFAULT);
        }

        // +1 for the NUL terminator.
        let Some(buf_len) = max_len.checked_add(1) else {
            return Err(Errno::EINVAL);
        };

        // Read up to the end of the user address space.
        let len = min(buf_len, USER_END - addr);

        // Allocate a vector to store the string.
        let mut string = Vec::new();
        if string.try_reserve_exact(len).is_err() {
            return Err(Errno::ENOMEM);
        }

        let mut copied_len = unsafe { usercopy_cstr(string.as_mut_ptr(), addr as *const u8, len)? };
        if copied_len == buf_len {
            // The string is longer than `max_len`.
            match too_long {
                TooLong::Error => return Err(Errno::ENAMETOOLONG),
                TooLong::Truncate => copied_len = max_len,
            }
        } else if copied_len == len {
            // Reached the end of the user address space.
            return Err(Errno::EFAULT);
        }

        unsafe { string.set_len(copied_len) };
        Ok(string)
    }

    /// Reads a path name.
    pub fn read_path(&self) -> Result<Vec<u8>, Errno> {
        // -1 for the NUL terminator.
        self.read(PATH_MAX - 1)
    }
}

pub struct IoVecIter {
    current: UserSlice<u8>,
    iovecs: Vec<IoVec>,
    next_iovec: usize,
    remaining: usize,
}

impl IoVecIter {
    fn from_slice(slice: UserSlice<u8>) -> Self {
        Self {
            current: slice,
            iovecs: Vec::new(),
            next_iovec: 0,
            remaining: slice.len(),
        }
    }

    fn from_iovecs(iovecs: UserSlice<IoVec>) -> Result<Self, Errno> {
        if iovecs.len() > IOV_MAX {
            return Err(Errno::EINVAL);
        }

        let iovecs = iovecs.read_to_vec()?;
        let mut total: usize = 0;
        for iovec in &iovecs {
            UserSlice::<u8>::new(iovec.iov_base, iovec.iov_len)?;
            let Some(new_total) = total.checked_add(iovec.iov_len) else {
                return Err(Errno::EINVAL);
            };

            total = new_total;
        }

        Ok(Self {
            current: UserSlice::empty(),
            iovecs,
            next_iovec: 0,
            remaining: total,
        })
    }

    fn next(&mut self, max_len: usize) -> Result<Option<UserSlice<u8>>, Errno> {
        while self.current.is_empty() {
            if self.next_iovec >= self.iovecs.len() {
                self.remaining = 0;
                return Ok(None);
            }

            let iovec = self.iovecs[self.next_iovec];
            self.current = UserSlice::new(iovec.iov_base, iovec.iov_len)?;
            self.next_iovec += 1;
        }

        let len = min(max_len, min(self.current.len(), self.remaining));
        if len == 0 {
            return Ok(None);
        }

        let (chunk, rest) = self.current.split_at(len);
        self.current = rest;
        self.remaining -= len;
        Ok(Some(chunk))
    }

    fn rewind(&mut self, len: usize) {
        self.current = UserSlice {
            addr: self.current.addr - len,
            len: self.current.len + len,
            _pd: PhantomData,
        };
        self.remaining += len;
    }
}

/// An immutable buffer to read from.
pub enum UserBuf<'a> {
    Slice(&'a [u8]),
    IoVec(IoVecIter),
}

impl<'a> UserBuf<'a> {
    pub fn from_slice(buf: &'a [u8]) -> Self {
        Self::Slice(buf)
    }

    pub fn new_user(addr: usize, len: usize) -> Result<Self, Errno> {
        let slice = UserSlice::new(addr, len)?;
        Ok(Self::IoVec(IoVecIter::from_slice(slice)))
    }

    pub fn new_iovecs(iov: usize, iovcnt: usize) -> Result<Self, Errno> {
        let iovecs = UserSlice::new(iov, iovcnt)?;
        Ok(Self::IoVec(IoVecIter::from_iovecs(iovecs)?))
    }

    /// Returns the number of bytes remaining to be read.
    pub fn remaining(&self) -> usize {
        match self {
            Self::Slice(buf) => buf.len(),
            Self::IoVec(chunks) => chunks.remaining,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Reads bytes up to `dst.len()` bytes into `dst`, and returns the number
    /// of bytes actually read.
    pub fn read(&mut self, dst: &mut [u8]) -> Result<usize, Errno> {
        let mut copied = 0;
        loop {
            match self.try_read(&mut dst[copied..])? {
                Copied::All(n) => {
                    return Ok(copied + n);
                }
                Copied::UntilFault(n) => {
                    copied += n;
                    self.trigger_page_faults()?;
                }
            }
        }
    }

    pub fn try_read(&mut self, dst: &mut [u8]) -> Result<Copied, Errno> {
        // SAFETY: `try_read_uninit` writes only initialized bytes.
        let dst = unsafe { &mut *(dst as *mut [u8] as *mut [MaybeUninit<u8>]) };
        let mut buf = UninitBuf::new(dst);
        self.try_read_uninit(&mut buf.cursor())
    }

    fn try_read_uninit(&mut self, dst: &mut UninitCursor<'_, u8>) -> Result<Copied, Errno> {
        match self {
            Self::Slice(buf) => {
                let len = min(dst.remaining(), buf.len());
                let (head, rest) = buf.split_at(len);
                dst.append(head);
                *buf = rest;
                Ok(Copied::All(len))
            }
            Self::IoVec(iter) => {
                let mut copied = 0;
                while let Some(chunk) = iter.next(dst.remaining())? {
                    let n = chunk.try_read(&mut dst.unfilled_mut()[..chunk.len()]);

                    // SAFETY: `try_read` has copied `n` bytes.
                    unsafe { dst.advance(n) };

                    copied += n;
                    if n < chunk.len() {
                        iter.rewind(chunk.len() - n);
                        return Ok(Copied::UntilFault(copied));
                    }
                }

                Ok(Copied::All(copied))
            }
        }
    }

    pub fn trigger_page_faults(&mut self) -> Result<(), Errno> {
        let Self::IoVec(iter) = self else {
            return Ok(());
        };

        let Some(chunk) = iter.next(1)? else {
            return Ok(());
        };

        iter.rewind(1);
        trigger_read_fault(chunk.addr)
    }

    /// Reads all bytes into a vector.
    pub fn read_to_vec(&mut self) -> Result<Vec<u8>, Errno> {
        let len = self.remaining();
        let mut vec = Vec::with_capacity(len);
        let mut buf = UninitBuf::new(&mut vec.spare_capacity_mut()[..len]);
        let mut cursor = buf.cursor();
        while let Copied::UntilFault(_) = self.try_read_uninit(&mut cursor)? {
            self.trigger_page_faults()?;
        }

        let filled_len = buf.filled().len();

        // SAFETY: The first `filled_len` bytes are filled.
        unsafe { vec.set_len(filled_len) };

        Ok(vec)
    }

    /// Reads bytes into a `VecDeque`.
    pub fn read_to_deque(
        &mut self,
        deque: &mut VecDeque<u8>,
        max_len: usize,
    ) -> Result<usize, Errno> {
        let old_len = deque.len();
        let len = min(max_len, self.remaining());
        if deque.try_reserve(len).is_err() {
            return Err(Errno::ENOMEM);
        }

        // Allocate space for the new bytes.
        deque.resize(old_len + len, 0);

        let (front, back) = deque.as_mut_slices();
        let front_start = min(old_len, front.len());
        let back_start = old_len - front_start;
        let first = &mut front[front_start..];

        // Read into the first part of the deque.
        let mut total_len = match self.read(first) {
            Ok(n) => n,
            Err(error) => {
                deque.truncate(old_len);
                return Err(error);
            }
        };

        if total_len == first.len() {
            // The first part is filled completely. Read into the second part.
            match self.read(&mut back[back_start..]) {
                Ok(n) => {
                    total_len += n;
                }
                Err(error) => {
                    deque.truncate(old_len);
                    return Err(error);
                }
            }
        }

        // Truncate the deque to the actual number of bytes read.
        deque.truncate(old_len + total_len);
        Ok(total_len)
    }
}

pub enum UserBufMut<'a> {
    Slice(&'a mut [u8]),
    Uninit(UninitCursor<'a, u8>),
    IoVec(IoVecIter),
}

impl<'a> UserBufMut<'a> {
    pub fn from_slice(buf: &'a mut [u8]) -> Self {
        Self::Slice(buf)
    }

    pub fn new_user(addr: usize, len: usize) -> Result<Self, Errno> {
        let slice = UserSlice::new(addr, len)?;
        Ok(Self::IoVec(IoVecIter::from_slice(slice)))
    }

    pub fn new_iovecs(iov: usize, iovcnt: usize) -> Result<Self, Errno> {
        let iovecs = UserSlice::new(iov, iovcnt)?;
        Ok(Self::IoVec(IoVecIter::from_iovecs(iovecs)?))
    }

    pub fn remaining(&self) -> usize {
        match self {
            Self::Slice(buf) => buf.len(),
            Self::Uninit(buf) => buf.remaining(),
            Self::IoVec(chunks) => chunks.remaining,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub fn write(&mut self, src: &[u8]) -> Result<usize, Errno> {
        let mut copied = 0;
        loop {
            match self.try_write(&src[copied..])? {
                Copied::All(n) => {
                    return Ok(copied + n);
                }
                Copied::UntilFault(n) => {
                    copied += n;
                    self.trigger_page_faults()?;
                }
            }
        }
    }

    pub fn try_write(&mut self, src: &[u8]) -> Result<Copied, Errno> {
        match self {
            Self::Slice(buf) => {
                let len = min(src.len(), buf.len());
                let Some(head) = buf.split_off_mut(..len) else {
                    return Ok(Copied::All(0));
                };

                head.copy_from_slice(&src[..len]);
                Ok(Copied::All(len))
            }
            Self::Uninit(buf) => Ok(Copied::All(buf.append(src))),
            Self::IoVec(chunks) => {
                let mut copied = 0;
                while let Some(chunk) = chunks.next(src.len() - copied)? {
                    let end = copied + chunk.len();
                    let n = chunk.try_write(&src[copied..end]);
                    copied += n;
                    if n < chunk.len() {
                        chunks.rewind(chunk.len() - n);
                        return Ok(Copied::UntilFault(copied));
                    }
                }

                Ok(Copied::All(copied))
            }
        }
    }

    pub fn trigger_page_faults(&mut self) -> Result<(), Errno> {
        let Self::IoVec(chunks) = self else {
            return Ok(());
        };

        let Some(chunk) = chunks.next(1)? else {
            return Ok(());
        };

        chunks.rewind(1);
        trigger_write_fault(chunk.addr)
    }

    /// Skips `len` bytes.
    pub fn advance(&mut self, len: usize) -> Result<usize, Errno> {
        match self {
            Self::Slice(buf) => {
                let len = min(len, buf.len());
                let Some(head) = buf.split_off_mut(..len) else {
                    return Ok(0);
                };

                Ok(head.len())
            }
            Self::Uninit(buf) => Ok(buf.append_zeros(len)),
            Self::IoVec(chunks) => {
                let mut skipped = 0;
                while let Some(chunk) = chunks.next(len - skipped)? {
                    skipped += chunk.len();
                }

                Ok(skipped)
            }
        }
    }

    pub fn write_pod<T: Pod>(&mut self, value: &T) -> Result<usize, Errno> {
        let ptr = (value as *const T).cast::<u8>();
        let bytes = unsafe { core::slice::from_raw_parts(ptr, size_of::<T>()) };
        self.write(bytes)
    }

    pub fn write_from_deque(&mut self, deque: &VecDeque<u8>, len: usize) -> Result<usize, Errno> {
        let len = min(len, deque.len());
        let (front, back) = deque.as_slices();
        let front_len = min(len, front.len());
        let n = self.write(&front[..front_len])?;
        if n < front_len {
            return Ok(n);
        }

        let m = self.write(&back[..len - front_len])?;
        Ok(n + m)
    }

    pub fn write_from_vmo(
        &mut self,
        vmo: &Vmo,
        offset: usize,
        len: usize,
    ) -> Result<Copied, Errno> {
        match self {
            Self::Slice(buf) => {
                let len = min(len, buf.len());
                let Some(head) = buf.split_off_mut(..len) else {
                    return Ok(Copied::All(0));
                };

                vmo.read_exact(offset, head)?;
                Ok(Copied::All(len))
            }
            Self::Uninit(buf) => {
                let len = min(len, buf.remaining());
                vmo.read_exact_uninit(offset, &mut buf.unfilled_mut()[..len])?;

                // SAFETY: `read_exact_uninit` fills `len` bytes.
                unsafe { buf.advance(len) };

                Ok(Copied::All(len))
            }
            Self::IoVec(chunks) => {
                let mut n = 0;
                while let Some(chunk) = chunks.next(len - n)? {
                    let chunk_offset = offset + n;
                    let dst = unsafe {
                        core::slice::from_raw_parts_mut(chunk.addr as *mut u8, chunk.len())
                    };

                    // Write to the user buffer directly from the kernel.
                    let read_len = match vmo.read(chunk_offset, dst) {
                        Ok(read_len) => read_len,
                        Err(ErrorCode::PageAbsent) => 0,
                        Err(error) => return Err(error.into()),
                    };

                    n += read_len;
                    if read_len < chunk.len() {
                        chunks.rewind(chunk.len() - read_len);
                        return Ok(Copied::UntilFault(n));
                    }
                }

                Ok(Copied::All(n))
            }
        }
    }
}
