use super::*;
use std::cell::Cell;

const TAG: &str = "nightly-26.4-2026-12-20-1a2b3c4";

fn check(pinned: Option<&str>, current: Option<&str>) -> (Result<(), ProveError>, u32) {
    let asked = Cell::new(0);
    let result = check_sums(TAG, pinned, &"a".repeat(64), || {
        asked.set(asked.get() + 1);
        current.map(str::to_owned)
    });
    (result, asked.get())
}

#[test]
fn a_different_checksum_list_is_accepted_only_when_the_index_now_names_it() {
    let (same, old, other) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    assert_eq!(check(None, None), (Ok(()), 0), "no pin");
    assert_eq!(check(Some(&same), None), (Ok(()), 0), "a match");
    assert_eq!(check(Some(&old), Some(&same)), (Ok(()), 1), "a newer index");
    for current in [Some(old.as_str()), Some(other.as_str()), None] {
        let (result, asked) = check(Some(&old), current);
        let message = result.unwrap_err().to_string();
        assert_eq!(asked, 1);
        assert!(message.contains(TAG), "{message}");
        assert!(message.contains("still being published"), "{message}");
        assert!(!message.contains("tampered"), "{message}");
    }
}
