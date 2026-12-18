//! ChaCha20 keystream generator.
//!
//! Ported from RustCrypto/stream-ciphers (MIT OR Apache-2.0).
//!
//! Copyright (c) 2019-2026 The RustCrypto Project Developers

const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];
const STATE_WORDS: usize = 16;
const BLOCK_LEN: usize = 64;
const DOUBLE_ROUNDS: usize = 10;

const KEY_LEN: usize = 32;

pub struct ChaCha20 {
    state: [u32; STATE_WORDS],
}

impl ChaCha20 {
    pub fn from_seed(seed: &[u8]) -> Option<Self> {
        if seed.len() < KEY_LEN {
            return None;
        }

        // The seed can be longer than a key. Fold it into the key so that
        // every seed byte affects the final key.
        let mut rng = Self::new(&[0; KEY_LEN]);
        for chunk in seed.chunks(KEY_LEN) {
            let mut key = [0; KEY_LEN];
            rng.fill(&mut key);

            for (i, byte) in chunk.iter().enumerate() {
                key[i] ^= *byte;
            }

            rng = Self::new(&key);
        }

        Some(rng)
    }

    fn new(key: &[u8; KEY_LEN]) -> Self {
        let mut state = [0; STATE_WORDS];
        state[..4].copy_from_slice(&CONSTANTS);

        let (words, _) = key.as_chunks::<4>();
        for (i, word) in words.iter().enumerate() {
            state[4 + i] = u32::from_le_bytes(*word);
        }

        Self { state }
    }

    pub fn fill(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(BLOCK_LEN) {
            let block = self.next_block();
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
    }

    fn next_block(&mut self) -> [u8; BLOCK_LEN] {
        let words = run_rounds(&self.state);

        let (low, overflowed) = self.state[12].overflowing_add(1);
        self.state[12] = low;
        if overflowed {
            self.state[13] = self.state[13].wrapping_add(1);
        }

        let mut block = [0; BLOCK_LEN];
        let (chunks, _) = block.as_chunks_mut::<4>();
        for (i, chunk) in chunks.iter_mut().enumerate() {
            *chunk = words[i].to_le_bytes();
        }

        block
    }
}

/// Run the ChaCha20 rounds (from RustCrypto).
fn run_rounds(state: &[u32; STATE_WORDS]) -> [u32; STATE_WORDS] {
    let mut res = *state;

    for _ in 0..DOUBLE_ROUNDS {
        // Column rounds.
        quarter_round(0, 4, 8, 12, &mut res);
        quarter_round(1, 5, 9, 13, &mut res);
        quarter_round(2, 6, 10, 14, &mut res);
        quarter_round(3, 7, 11, 15, &mut res);

        // Diagonal rounds.
        quarter_round(0, 5, 10, 15, &mut res);
        quarter_round(1, 6, 11, 12, &mut res);
        quarter_round(2, 7, 8, 13, &mut res);
        quarter_round(3, 4, 9, 14, &mut res);
    }

    for i in 0..STATE_WORDS {
        res[i] = res[i].wrapping_add(state[i]);
    }

    res
}

/// ChaCha20 quarter round implementation (from RustCrypto).
fn quarter_round(a: usize, b: usize, c: usize, d: usize, state: &mut [u32; STATE_WORDS]) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8439, section 2.3.2.
    #[test]
    fn test_rfc8439_block() {
        let mut key = [0; KEY_LEN];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = i as u8;
        }

        let mut rng = ChaCha20::new(&key);
        rng.state[12..].copy_from_slice(&[1, 0x0900_0000, 0x4a00_0000, 0]);

        let expected = [
            0x10, 0xf1, 0xe7, 0xe4, 0xd1, 0x3b, 0x59, 0x15, 0x50, 0x0f, 0xdd, 0x1f, 0xa3, 0x20,
            0x71, 0xc4, 0xc7, 0xd1, 0xf4, 0xc7, 0x33, 0xc0, 0x68, 0x03, 0x04, 0x22, 0xaa, 0x9a,
            0xc3, 0xd4, 0x6c, 0x4e, 0xd2, 0x82, 0x64, 0x46, 0x07, 0x9f, 0xaa, 0x09, 0x14, 0xc2,
            0xd7, 0x05, 0xd9, 0x8b, 0x02, 0xa2, 0xb5, 0x12, 0x9c, 0xd1, 0xde, 0x16, 0x4e, 0xb9,
            0xcb, 0xd0, 0x83, 0xe8, 0xa2, 0x50, 0x3c, 0x4e,
        ];
        assert_eq!(rng.next_block(), expected);
    }

    #[test]
    fn test_from_seed_uses_all_bytes() {
        let seed = [0xab; KEY_LEN * 2 + 1];
        let Some(mut original) = ChaCha20::from_seed(&seed) else {
            panic!("seed is rejected");
        };
        let original_block = original.next_block();

        for i in 0..seed.len() {
            let mut modified_seed = seed;
            modified_seed[i] ^= 1;
            let Some(mut modified) = ChaCha20::from_seed(&modified_seed) else {
                panic!("seed is rejected");
            };
            assert_ne!(modified.next_block(), original_block);
        }
    }

    #[test]
    fn test_from_seed_too_short() {
        assert!(ChaCha20::from_seed(&[]).is_none());
        assert!(ChaCha20::from_seed(&[0xab; KEY_LEN - 1]).is_none());
    }

    #[test]
    fn test_fill_advances() {
        let mut rng = ChaCha20::new(&[0; KEY_LEN]);
        let mut first = [0; BLOCK_LEN + 1];
        let mut second = [0; BLOCK_LEN + 1];
        rng.fill(&mut first);
        rng.fill(&mut second);
        assert_eq!(first[..4], [0x76, 0xb8, 0xe0, 0xad]);
        assert_ne!(first[..BLOCK_LEN], second[..BLOCK_LEN]);
        assert_eq!(rng.state[12], 4);
    }

    #[test]
    fn test_counter_carry() {
        let mut rng = ChaCha20::new(&[0; KEY_LEN]);
        rng.state[12] = u32::MAX;
        rng.next_block();
        assert_eq!(rng.state[12..14], [0, 1]);
    }
}
