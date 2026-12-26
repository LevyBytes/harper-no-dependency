//! Random numbers for training.

use std::hash::{BuildHasher, RandomState};

/// A seeded source of random numbers, so that training runs are repeatable.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A source with another seed every time, for choices that need not be repeatable.
    pub fn unseeded() -> Self {
        Self(RandomState::new().hash_one(0u8))
    }

    /// The next number of the SplitMix64 generator.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `[0, 1)`.
    pub fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A normally distributed number with mean 0.
    pub fn normal(&mut self, std: f32) -> f32 {
        let u1 = 1.0 - self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos() * std
    }

    /// Takes `amount` of the items, or all of them when there are fewer, in random order and none
    /// of them twice.
    pub fn sample<T: Clone>(&mut self, items: &[T], amount: usize) -> Vec<T> {
        let amount = amount.min(items.len());
        let mut places: Vec<usize> = (0..items.len()).collect();

        // The first steps of a Fisher-Yates shuffle.
        for i in 0..amount {
            let left = (items.len() - i) as u64;
            places.swap(i, i + (self.next_u64() % left) as usize);
        }

        places[..amount]
            .iter()
            .map(|&place| items[place].clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Random;

    #[test]
    fn a_seed_keeps_its_numbers() {
        // The published test values of SplitMix64.
        let mut random = Random::new(1_234_567);

        assert_eq!(random.next_u64(), 6_457_827_717_110_365_317);
        assert_eq!(random.next_u64(), 3_203_168_211_198_807_973);
        assert_eq!(random.next_u64(), 9_817_491_932_198_370_423);
    }

    #[test]
    fn sources_without_a_seed_differ() {
        assert_ne!(Random::unseeded().next_u64(), Random::unseeded().next_u64());
    }

    #[test]
    fn sample_takes_every_item_equally_often() {
        let items: Vec<usize> = (0..10).collect();
        let mut random = Random::new(7);
        let mut taken = [0; 10];
        let mut taken_first = [0; 10];

        for _ in 0..1000 {
            let mut sample = random.sample(&items, 3);

            taken_first[sample[0]] += 1;
            for &item in &sample {
                taken[item] += 1;
            }

            sample.sort_unstable();
            sample.dedup();
            assert_eq!(sample.len(), 3);
        }

        assert!(taken.iter().all(|times| (200..400).contains(times)));
        assert!(taken_first.iter().all(|times| (50..150).contains(times)));
    }

    #[test]
    fn sample_never_takes_more_than_there_is() {
        let items = ["a", "b", "c", "d"];
        let mut sample = Random::new(7).sample(&items, 10);
        sample.sort_unstable();

        assert_eq!(sample, items);
        assert!(Random::new(7).sample(&items, 0).is_empty());
        assert!(Random::new(7).sample::<u8>(&[], 10).is_empty());
    }
}
