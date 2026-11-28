//! Hash maps and sets with a fixed hasher. The standard ones seed their hasher at random in every process, so the
//! order in which they iterate changes from run to run; a search that walks one — the defects of a layout, the segments
//! of a group — would find another winner on the same spec and seed. These iterate in one order on every run: the
//! hasher has no seed. It is the multiply-and-rotate hash of the Rust compiler: the keys are indexes, points and names
//! the engine builds itself, so a hash that resists crafted keys buys nothing, and SipHash cost a twentieth of the
//! search. Every map and set of the engine is one of these.

use std::hash::{BuildHasherDefault, Hasher};

/// The state of the hash: each word of a key is rotated in, mixed by an exclusive or and multiplied by an odd constant.
#[derive(Default)]
pub struct FixedHasher(u64);

/// The odd multiplier and the rotation of the compiler's hash.
const MULTIPLIER: u64 = 0x517c_c1b7_2722_0a95;
const ROTATION: u32 = 5;

impl FixedHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(ROTATION) ^ word).wrapping_mul(MULTIPLIER);
    }
}

impl Hasher for FixedHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut words = bytes.chunks_exact(size_of::<u64>());
        for word in &mut words {
            self.add(u64::from_le_bytes(word.try_into().expect("a chunk of eight bytes")));
        }
        words.remainder().iter().for_each(|&byte| self.add(u64::from(byte)));
    }

    fn write_u32(&mut self, value: u32) {
        self.add(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// The hasher of every map and set.
pub type FixedState = BuildHasherDefault<FixedHasher>;

pub type HashMap<K, V> = std::collections::HashMap<K, V, FixedState>;

pub type HashSet<T> = std::collections::HashSet<T, FixedState>;
