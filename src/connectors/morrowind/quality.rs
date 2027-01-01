//! Connector balance. Scoring cannot grant capabilities or replace engine verification.
use harness_core::services::checks::{self, Outcome};
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

pub const CURVE: [i16; 6] = [0, 5, 12, 25, 48, 80];

pub fn resolve(base: i16, grade: i16, roll: u8) -> Outcome {
    checks::resolve(base, grade, &CURVE, roll).unwrap_or(Outcome {
        chance: 0,
        modifier: 0,
        success: false,
    })
}

pub fn roll(actor: &str, action: &str) -> u8 {
    // Sender ids, translations and paraphrases must not buy another roll.
    static SESSION: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    (SESSION.hash_one((actor, action)) % 100 + 1) as u8
}
#[test]
fn grades_cover_every_percentile_without_overriding_eligibility() {
    assert!(!resolve(100, 6, 1).success);
    assert!(!resolve(100, 0, 0).success);
    for roll in 1..=100 {
        assert!(!resolve(70, -5, roll).success);
        assert!(resolve(20, 5, roll).success);
        assert_eq!(resolve(50, 0, roll).success, roll <= 50);
    }
}
