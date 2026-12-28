use std::collections;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::OnceLock;

/// A map with a fast hasher. Make an empty one with `default`.
pub type HashMap<K, V> = collections::HashMap<K, V, FastState>;

/// A set with a fast hasher. Make an empty one with `default`.
pub type HashSet<T> = collections::HashSet<T, FastState>;

/// Odd numbers whose bits have no pattern: the first digits of the fractions of the square roots of
/// 2, 3 and 5, the last one with its lowest bit set.
const FIRST: u64 = 0x6a09_e667_f3bc_c909;
const SECOND: u64 = 0xbb67_ae85_84ca_a73b;
const THIRD: u64 = 0x3c6e_f372_fe94_f82b;

/// Makes [`FastHasher`]s. The default one starts with a number that is random for every process, so
/// that nobody can choose keys that all land in the same place of a map.
#[derive(Clone, Copy, Debug)]
pub struct FastState {
    seed: u64,
}

impl FastState {
    /// The same hashes in every process and on every computer.
    pub const fn fixed() -> Self {
        Self { seed: FIRST }
    }
}

impl Default for FastState {
    fn default() -> Self {
        static SEED: OnceLock<u64> = OnceLock::new();

        Self {
            seed: *SEED.get_or_init(|| RandomState::new().hash_one(FIRST)),
        }
    }
}

impl BuildHasher for FastState {
    type Hasher = FastHasher;

    fn build_hasher(&self) -> FastHasher {
        FastHasher { state: self.seed }
    }
}

/// A hasher for the short keys of the maps in Harper, much faster than that of the standard library.
/// It is no cryptographic hash.
///
/// Every number is multiplied into the state, and the upper half of the product goes back into the
/// lower one, so that each bit of the input reaches all bits of the state.
#[derive(Clone, Debug)]
pub struct FastHasher {
    state: u64,
}

const fn multiply(a: u64, b: u64) -> u64 {
    let product = a as u128 * b as u128;
    product as u64 ^ (product >> 64) as u64
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.write_u64(u64::from_le_bytes(*word));
        }

        if !rest.is_empty() {
            // The number of bytes is part of the last number, so that zeros at the end count.
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            last[7] = rest.len() as u8;
            self.write_u64(u64::from_le_bytes(last));
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(value.into());
    }

    fn write_u16(&mut self, value: u16) {
        self.write_u64(value.into());
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }

    fn write_u64(&mut self, value: u64) {
        self.state = multiply(self.state ^ value, SECOND);
    }

    fn write_u128(&mut self, value: u128) {
        self.write_u64(value as u64);
        self.write_u64((value >> 64) as u64);
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn finish(&self) -> u64 {
        multiply(self.state ^ FIRST, THIRD)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::hash::{BuildHasher, Hash};

    use super::FastState;

    fn hash(value: impl Hash) -> u64 {
        FastState::fixed().hash_one(value)
    }

    #[test]
    fn different_keys_have_different_hashes() {
        let mut hashes = HashSet::new();
        let mut count = 0;
        let mut add = |hash| {
            count += 1;
            hashes.insert(hash);
        };

        for i in 1..100_000u64 {
            add(hash(i));
            add(hash(i << 40));
            add(hash([i as u32, 0].as_slice()));
            add(hash(i.to_string()));
        }
        // Zeros at the end, and the place where one text ends and the next one starts.
        for length in 0..40 {
            add(hash(vec![0u8; length]));
            add(hash(("x".repeat(length), "x".repeat(40 - length))));
        }

        assert_eq!(hashes.len(), count);
    }

    /// Changing one bit of a key changes about half the bits of its hash, the lowest ones included,
    /// which are the ones that choose the place in a map.
    #[test]
    fn every_bit_counts() {
        let mut changes = [0u32; 64];
        let mut pairs = 0;

        for key in 0..200u64 {
            for bit in 0..64 {
                let difference = hash(key) ^ hash(key ^ (1 << bit));
                for (place, changes) in changes.iter_mut().enumerate() {
                    *changes += (difference >> place & 1) as u32;
                }
                pairs += 1;
            }
        }

        for (place, changes) in changes.into_iter().enumerate() {
            let share = f64::from(changes) / f64::from(pairs);
            assert!((0.45..0.55).contains(&share), "bit {place}: {share}");
        }
    }

    #[test]
    fn the_default_is_one_for_the_process() {
        let (a, b) = (FastState::default(), FastState::default());
        assert_eq!(a.hash_one("word"), b.hash_one("word"));
        assert_ne!(a.hash_one("word"), FastState::fixed().hash_one("word"));
    }
}
