use super::seeded;
use crate::todotxt::Id;

/// The ids drawn from a seed are the same each time they are drawn, from
/// the alphabet, one after the other, and spread over the ids of a length
/// whatever the seed.
#[test]
fn a_seed_draws_the_same_ids() {
    let first = seeded(b"old/key")(6);
    assert_eq!(first, seeded(b"old/key")(6));
    assert!(Id::new(&first).is_some(), "{first}");
    let mut ids = seeded(b"old/key");
    assert_eq!((ids(6), ids(6) == first), (first, false));
    let mut spread: Vec<String> = (0..1000)
        .map(|n| seeded(format!("k{n}").as_bytes())(4))
        .collect();
    spread.sort();
    spread.dedup();
    assert!(spread.len() >= 990, "{}", spread.len());
}
