use core::ops::Range;

pub struct Bitmap {
    words: *mut u64,
    num_words: usize,
    first_free_word: usize,
}

impl Bitmap {
    /// # Safety
    ///
    /// `words` is `num_bits.div_ceil(64)` words long, is exclusively owned by
    /// this bitmap, and is not freed until the bitmap is dropped.
    pub unsafe fn new(words: *mut u64, num_bits: usize) -> Self {
        let num_words = num_bits.div_ceil(64);
        unsafe {
            words.write_bytes(0, num_words);
        }

        let tail_bits = num_bits % 64;
        if tail_bits != 0 {
            // Mark the bits after `num_bits` in the last word as "1"s so
            // that find_zeros() never returns them.
            unsafe {
                *words.add(num_words - 1) = u64::MAX << tail_bits;
            }
        }

        Self {
            words,
            num_words,
            first_free_word: 0,
        }
    }

    /// Returns the `index`-th word.
    fn word(&self, index: usize) -> u64 {
        unsafe { *self.words.add(index) }
    }

    /// Returns the index of the first zero bit.
    fn find_first_zero(&mut self) -> Option<usize> {
        for index in self.first_free_word..self.num_words {
            let word = self.word(index);
            // Is all bits set?
            if word != u64::MAX {
                self.first_free_word = index;
                return Some(index * 64 + word.trailing_ones() as usize);
            }
        }

        // No zero bits found.
        self.first_free_word = self.num_words;
        None
    }

    /// Finds `n` consecutive zero bits.
    ///
    /// This method does not modify the bitmap. To mark the bits with ones, use
    /// `set()`.
    pub fn find_zeros(&mut self, n: usize) -> Option<Range<usize>> {
        // Fast path: The single bit case.
        if n == 1 {
            let bit = self.find_first_zero()?;
            return Some(bit..bit + 1);
        }

        let mut num_zeros = 0;
        for index in self.first_free_word..self.num_words {
            let word = self.word(index);
            if word == u64::MAX {
                // All bits are set. We can't use this word.
                num_zeros = 0;
                continue;
            }

            if word == 0 && num_zeros + 64 < n {
                // All bits are zero, and we need more zeros.
                num_zeros += 64;
                continue;
            }

            // Read each bit in the word.
            for bit in 0..64 {
                if word & (1 << bit) != 0 {
                    // This bit is set. Restart from the next bit.
                    num_zeros = 0;
                    continue;
                }

                // The bit is zero.
                num_zeros += 1;
                if num_zeros == n {
                    // Finally! We've found `n` consecutive zeros.
                    let end = index * 64 + bit + 1;
                    return Some(end - n..end);
                }
            }
        }

        None
    }

    /// Marks the bits in `range` as ones.
    pub fn set(&mut self, range: Range<usize>) {
        for i in range {
            unsafe {
                *self.words.add(i / 64) |= 1 << (i % 64);
            }
        }
    }

    /// Marks the bits in `range` as zeros.
    pub fn clear(&mut self, range: Range<usize>) {
        let first_word = range.start / 64;
        for i in range {
            unsafe {
                *self.words.add(i / 64) &= !(1 << (i % 64));
            }
        }

        if first_word < self.first_free_word {
            self.first_free_word = first_word;
        }
    }
}

// SAFETY: Bitmap owns `words` exclusively.
unsafe impl Send for Bitmap {}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use super::*;

    #[test]
    fn test_single_bit() {
        let mut words = vec![0u64; 1];
        let mut bitmap = unsafe { Bitmap::new(words.as_mut_ptr(), 1) };
        assert_eq!(bitmap.find_zeros(1), Some(0..1));
        bitmap.set(0..1);
        assert_eq!(bitmap.find_zeros(1), None);
    }

    #[test]
    fn test_multiple_bits() {
        let mut words = vec![0u64; 1];
        let mut bitmap = unsafe { Bitmap::new(words.as_mut_ptr(), 7) };
        assert_eq!(bitmap.find_zeros(5), Some(0..5));
        bitmap.set(0..5);
        assert_eq!(bitmap.find_zeros(5), None);
        bitmap.clear(0..5);
        assert_eq!(bitmap.find_zeros(5), Some(0..5));
    }

    #[test]
    fn test_partial_last_word() {
        let mut words = vec![0u64; 1];
        let mut bitmap = unsafe { Bitmap::new(words.as_mut_ptr(), 3) };
        assert_eq!(bitmap.find_zeros(3), Some(0..3));
        assert_eq!(bitmap.find_zeros(4), None);
    }
}
