//! Deterministic chance.
//!
//! A roll is a pure function of the world's seed, what is being rolled for,
//! and the things involved. There is no generator state to advance, which
//! buys two properties a stream of random numbers cannot give:
//!
//! - adding a new kind of roll somewhere never changes the outcome of any
//!   existing roll, so old saves replay the same way after an update;
//! - the outcome does not depend on how many other rolls happened first, so
//!   work may be reordered or skipped without disturbing history.
//!
//! Callers make a roll unique by what they pass as `keys`: the ids involved
//! and the time, so the same question asked at a later moment gets a fresh
//! answer.

use serde::{Deserialize, Serialize};

/// SplitMix64's increment (the 64-bit golden ratio), used to separate
/// successive keys.
const STEP: u64 = 0x9E37_79B9_7F4A_7C15;

/// SplitMix64's finalizer. Hand-rolled rather than taken from a crate so the
/// numbers can never change under a dependency upgrade.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// FNV-1a over the purpose label, so each purpose gets its own unrelated
/// family of rolls.
fn label(purpose: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in purpose.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Dice {
    seed: u64,
}

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice { seed }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// A uniform 64-bit value for this purpose and these keys.
    pub fn roll(&self, purpose: &str, keys: &[u64]) -> u64 {
        let mut state = mix(self.seed ^ label(purpose));
        for key in keys {
            state = mix(state.wrapping_add(STEP) ^ *key);
        }
        state
    }

    /// A value in `0..bound`, or 0 when `bound` is 0.
    pub fn below(&self, purpose: &str, keys: &[u64], bound: u64) -> u64 {
        // Scaling by a widening multiply instead of `%` keeps the low-order
        // bias of a modulo out of small bounds. The shifted product is
        // always below `bound`, so it fits back into a u64.
        let wide = u128::from(self.roll(purpose, keys)) * u128::from(bound);
        (wide >> 64) as u64
    }

    /// True `numerator` times in `denominator`. Never true when the
    /// denominator is zero.
    pub fn chance(&self, purpose: &str, keys: &[u64], numerator: u64, denominator: u64) -> bool {
        self.below(purpose, keys, denominator) < numerator.min(denominator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_question_always_gets_the_same_answer() {
        let dice = Dice::new(7);
        assert_eq!(
            dice.roll("search", &[1, 2, 3]),
            dice.roll("search", &[1, 2, 3])
        );
    }

    #[test]
    fn purpose_keys_order_and_seed_all_change_the_answer() {
        let dice = Dice::new(7);
        let base = dice.roll("search", &[1, 2]);
        assert_ne!(base, dice.roll("ambush", &[1, 2]));
        assert_ne!(base, dice.roll("search", &[2, 1]));
        assert_ne!(base, dice.roll("search", &[1, 2, 0]));
        assert_ne!(base, Dice::new(8).roll("search", &[1, 2]));
    }

    #[test]
    fn bounded_rolls_stay_in_range_and_cover_it() {
        let dice = Dice::new(99);
        let mut seen = [0u32; 6];
        for key in 0..6_000u64 {
            let face = dice.below("die", &[key], 6);
            seen[face as usize] += 1;
        }
        // 1,000 expected per face; a face far outside that means the mixing
        // is broken, not that the dice were unlucky.
        assert!(
            seen.iter().all(|count| (800..1200).contains(count)),
            "{seen:?}"
        );
        assert_eq!(dice.below("die", &[1], 0), 0);
    }

    #[test]
    fn chance_respects_its_odds_at_the_extremes() {
        let dice = Dice::new(3);
        for key in 0..200u64 {
            assert!(!dice.chance("never", &[key], 0, 10));
            assert!(dice.chance("always", &[key], 10, 10));
            assert!(!dice.chance("undefined", &[key], 1, 0));
        }
    }
}
