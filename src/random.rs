//! Seeded random number generator (mulberry32): one seed gives the same sequence on any machine.

#[derive(Debug, Clone)]
pub struct Random {
    state: u32,
}

impl Random {
    pub fn new(seed: u32) -> Random {
        Random { state: seed }
    }

    /// Number in [0, 1).
    pub fn next_fraction(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 15)).wrapping_mul(mixed | 1);
        mixed ^= mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(mixed | 61));
        (mixed ^ (mixed >> 14)) as f64 / 4_294_967_296.0
    }

    /// Integer in [0, count).
    pub fn below(&mut self, count: usize) -> usize {
        (self.next_fraction() * count as f64).floor() as usize
    }

    /// Integer in [low, high].
    pub fn between(&mut self, low: i32, high: i32) -> i32 {
        low + (self.next_fraction() * (high - low + 1) as f64).floor() as i32
    }

    pub fn chance(&mut self, probability: f64) -> bool {
        self.next_fraction() < probability
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn shuffled<T: Clone>(&mut self, items: &[T]) -> Vec<T> {
        let mut out = items.to_vec();
        for index in (1..out.len()).rev() {
            let other = (self.next_fraction() * (index + 1) as f64).floor() as usize;
            out.swap(index, other);
        }
        out
    }

    /// Weighted choice: weights are non-negative; if all are zero, the choice is uniform.
    pub fn weighted_index(&mut self, weights: &[f64]) -> usize {
        let total: f64 = weights.iter().map(|weight| weight.max(0.0)).sum();
        if total <= 0.0 {
            return self.below(weights.len());
        }
        let mut remaining = self.next_fraction() * total;
        for (index, weight) in weights.iter().enumerate() {
            remaining -= weight.max(0.0);
            if remaining <= 0.0 {
                return index;
            }
        }
        weights.len() - 1
    }

    /// New seed for a child: the child gets its own sequence.
    pub fn fork_seed(&mut self) -> u32 {
        (self.next_fraction() * 4_294_967_296.0).floor() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_repeats_the_sequence_within_the_unit_interval() {
        const SEED: u32 = 7;
        const SAMPLES: usize = 1000;
        let mut first = Random::new(SEED);
        let mut second = Random::new(SEED);
        for _ in 0..SAMPLES {
            let value = first.next_fraction();
            assert_eq!(value, second.next_fraction());
            assert!((0.0..1.0).contains(&value));
        }
    }

    #[test]
    fn weighted_choice_ignores_nonpositive_weights_and_falls_back_to_uniform() {
        const SAMPLES: usize = 32;
        let mut random = Random::new(1);
        for _ in 0..SAMPLES {
            for weights in [[0.0, 1.0], [-1.0, 1.0]] {
                assert_eq!(random.weighted_index(&weights), 1);
            }
            for weights in [[0.0, 0.0], [-1.0, 0.0], [1.0, 1.0]] {
                let mut uniform = random.clone();
                assert_eq!(random.weighted_index(&weights), uniform.below(weights.len()));
            }
        }
    }
}
