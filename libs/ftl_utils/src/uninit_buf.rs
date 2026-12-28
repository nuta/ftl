//! An uninitialized buffer writer, inspired by [`std::io::BorrowedBuf`] (but
//! simpler).
use core::cmp::min;
use core::mem::MaybeUninit;

/// An uninitialized buffer.
pub struct UninitBuf<'a, T: Copy> {
    buf: &'a mut [MaybeUninit<T>],
    filled_len: usize,
}

impl<'a, T: Copy> UninitBuf<'a, T> {
    pub fn new(buf: &'a mut [MaybeUninit<T>]) -> Self {
        Self { buf, filled_len: 0 }
    }

    pub fn filled(&self) -> &[T] {
        // SAFETY: The first `filled_len` bytes are filled.
        unsafe { self.buf[..self.filled_len].assume_init_ref() }
    }

    pub fn cursor(&mut self) -> UninitCursor<'_, T> {
        UninitCursor {
            buf: &mut *self.buf,
            filled_len: &mut self.filled_len,
        }
    }
}

/// A cursor to write into [`UninitBuf`].
pub struct UninitCursor<'a, T: Copy> {
    buf: &'a mut [MaybeUninit<T>],
    filled_len: &'a mut usize,
}

impl<'a, T: Copy> UninitCursor<'a, T> {
    pub fn remaining(&self) -> usize {
        self.buf.len() - *self.filled_len
    }

    /// Appends `src` to the buffer, and returns the appended length.
    pub fn append(&mut self, src: &[T]) -> usize {
        let len = min(src.len(), self.remaining());
        let dst = &mut self.unfilled_mut()[..len];

        dst.write_copy_of_slice(&src[..len]);
        *self.filled_len += len;
        len
    }

    pub fn unfilled_mut(&mut self) -> &mut [MaybeUninit<T>] {
        &mut self.buf[*self.filled_len..]
    }

    /// Advances the filled length by `len`.
    ///
    /// # Safety
    ///
    /// The bytes must be initialized.
    pub unsafe fn advance(&mut self, len: usize) {
        *self.filled_len += len;
    }
}

impl<'a> UninitCursor<'a, u8> {
    /// Appends up to `len` zeros, and returns the appended length.
    pub fn append_zeros(&mut self, len: usize) -> usize {
        let len = min(len, self.remaining());
        self.unfilled_mut()[..len].fill(MaybeUninit::new(0));
        *self.filled_len += len;
        len
    }
}
