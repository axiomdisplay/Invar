//! Deterministic random number generation for the fuzz campaign.
//!
//! # Purpose
//!
//! The campaign must be reproducible: the same campaign seed must
//! produce the same generated programs, the same mutations, and the
//! same outcomes on every machine. This module provides the
//! deterministic pseudo random stream every generator consumes. No
//! system entropy, time, or address information enters the stream.
//!
//! # How It Works
//!
//! The generator is `SplitMix64`. Each step advances a 64 bit state by
//! the golden ratio increment `0x9E3779B97F4A7C15` and mixes the state
//! with the published avalanche function. The constant set is the
//! published reference set, so an independent implementation
//! reproduces the stream bit for bit.
//!
//! # Why `SplitMix64`
//!
//! The algorithm needs no third party dependency, has a single word of
//! state, passes the `BigCrush` statistical battery, and produces a
//! distinct stream for every seed without warmup. The statistical
//! quality is sufficient for input generation; the campaign makes no
//! cryptographic claim.
//!
//! # Limitations
//!
//! The stream is not cryptographically secure and must not be used for
//! security purposes. A fresh [`Rng`] with the same seed produces the
//! same sequence, which is the required reproducibility contract.

/// The `SplitMix64` golden ratio increment.
const GOLDEN_RATIO: u64 = 0x9E37_79B9_7F4A_7C15;

/// A deterministic `SplitMix64` pseudo random stream.
///
/// One instance owns one stream. Deriving a child stream with
/// [`Rng::child`] instead of sharing one stream keeps independent
/// targets independent: the iterations of one target never change the
/// inputs of another.
#[derive(Debug, Clone)]
pub struct Rng {
    /// The 64 bit stream state.
    state: u64,
}

impl Rng {
    /// Creates a stream from a seed.
    ///
    /// The seed value itself is never returned as an output, so every
    /// seed produces a usable stream immediately.
    #[must_use]
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }

    /// Derives an independent child stream from this stream.
    ///
    /// The child consumes one output of the parent, so children
    /// created at the same parent position receive distinct states.
    #[must_use]
    pub fn child(&mut self) -> Rng {
        Rng::new(self.next_u64())
    }

    /// Returns the next 64 bit output.
    ///
    /// The state advances before mixing, so the returned value never
    /// equals a previously returned value of this stream position.
    #[must_use]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN_RATIO);
        mix(self.state)
    }

    /// Returns a value in the range `0..bound`.
    ///
    /// The rejection method keeps every value in the range equally
    /// likely. The bound must not be zero; a zero bound is a caller
    /// contract violation and panics, mirroring `usize` arithmetic.
    ///
    /// # Panics
    ///
    /// Panics when `bound` is zero.
    #[must_use]
    pub fn below(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "a below call must receive a positive bound");
        let bound = u64::try_from(bound).unwrap_or(u64::MAX);
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let value = self.next_u64();
            if value < zone {
                return usize::try_from(value % bound).unwrap_or(0);
            }
        }
    }

    /// Returns a value in the inclusive range `low..=high`.
    ///
    /// The range must contain at least one value.
    ///
    /// # Panics
    ///
    /// Panics when `low` is greater than `high`.
    #[must_use]
    pub fn between(&mut self, low: usize, high: usize) -> usize {
        assert!(low <= high, "a between call must receive an ordered range");
        if low == high {
            return low;
        }
        low + self.below(high - low + 1)
    }

    /// Returns true with the probability `weight` of one in `sides`.
    ///
    /// A call with `sides` of one always returns true, which lets
    /// callers express forced branches without a special case.
    #[must_use]
    pub fn one_in(&mut self, sides: usize) -> bool {
        self.below(sides) == 0
    }

    /// Returns a copy of an element of the slice.
    ///
    /// The slice must not be empty; an empty slice is a caller
    /// contract violation.
    ///
    /// # Panics
    ///
    /// Panics when `items` is empty.
    #[must_use]
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "a pick call must receive a choice");
        &items[self.below(items.len())]
    }
}

/// The `SplitMix64` bit avalanche function.
///
/// The constants are the published reference set; the third constant
/// has fifteen significant hexadecimal digits.
fn mix(value: u64) -> u64 {
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x094D_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::{GOLDEN_RATIO, Rng, mix};

    /// Two streams with equal seeds produce equal output sequences.
    #[test]
    fn equal_seeds_reproduce_the_stream() {
        let mut left = Rng::new(42);
        let mut right = Rng::new(42);
        for _ in 0..1000 {
            assert_eq!(left.next_u64(), right.next_u64());
        }
    }

    /// Different seeds produce different first outputs.
    #[test]
    fn different_seeds_diverge() {
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }

    /// The reference vector of the published algorithm holds.
    #[test]
    fn reference_vector_holds() {
        let mut rng = Rng::new(0);
        assert_eq!(rng.next_u64(), 0x8AD2_A839_AAF9_CDAF);
        assert_eq!(rng.next_u64(), 0xB458_9E6B_15F9_65F4);
    }

    /// The below call stays inside its range and covers it.
    #[test]
    fn below_stays_in_range() {
        let mut rng = Rng::new(7);
        let mut seen = [false; 8];
        for _ in 0..800 {
            let value = rng.below(8);
            assert!(value < 8);
            seen[value] = true;
        }
        assert!(seen.iter().all(|hit| *hit));
    }

    /// The child streams of one parent differ from each other.
    #[test]
    fn children_diverge() {
        let mut parent = Rng::new(99);
        let mut left = parent.child();
        let mut right = parent.child();
        assert_ne!(left.next_u64(), right.next_u64());
    }

    /// The avalanche function flips its output for nearby inputs.
    #[test]
    fn mix_avalanches() {
        assert_ne!(mix(GOLDEN_RATIO), mix(GOLDEN_RATIO + 1));
    }
}
