//! An explicit game update can advance a followed build, not change its channel or game line.
use super::compare_game_versions;
use crate::instances::{Channel, GameLine};

/// An unselected launcher can select its first build. Otherwise, move only from the latest
/// install on the same channel and game line. Legacy, imported and unsigned developer choices
/// stay put.
pub fn select_after_update(
    selected: Option<&str>,
    installed_before: &[String],
    target: &str,
) -> bool {
    let (Some(channel), Some(line)) = (Channel::of_build(target), GameLine::of_tag(target)) else {
        return false;
    };
    let Some(selected) = selected else {
        return true;
    };
    Channel::of_build(selected) == Some(channel)
        && GameLine::of_tag(selected).as_ref() == Some(&line)
        && installed_before
            .iter()
            .filter(|tag| {
                Channel::of_build(tag) == Some(channel)
                    && GameLine::of_tag(tag).as_ref() == Some(&line)
            })
            .all(|tag| compare_game_versions(selected, tag).is_ge())
        && compare_game_versions(target, selected).is_ge()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_selection_stays_stable() {
        let installed = ["nightly-2026-11-20-aaaaaaa".into(), "26.3-0.1.0".into()];
        assert!(!select_after_update(
            Some("26.3-0.1.0"),
            &installed,
            "nightly-2026-11-21-aaaaaaa"
        ));
        assert!(select_after_update(
            Some("26.3-0.1.0"),
            &installed,
            "26.3-0.1.1"
        ));
        assert!(!select_after_update(
            Some("nightly-2026-11-20-aaaaaaa"),
            &installed,
            "26.3-0.1.1"
        ));
        assert!(!select_after_update(
            Some("v0.2.95"),
            &installed,
            "26.3-0.1.1"
        ));
    }

    #[test]
    fn selection_never_crosses_game_lines_and_advances_within_its_own_line() {
        let installed = [
            "26.4.1-0.1.0".into(),
            "26.4-0.1.0".into(),
            "26.3-0.1.0".into(),
            "nightly-26.4-2026-12-19-bbbbbbb".into(),
            "nightly-2026-12-19-aaaaaaa".into(),
            "dev-26.4-2026-12-19-bbbbbbb".into(),
            "dev-2026-12-19-aaaaaaa".into(),
        ];
        // Never cross from 26.3 -> 26.4 or 26.4 -> 26.4.1.
        assert!(!select_after_update(
            Some("26.3-0.1.0"),
            &installed,
            "26.4-0.1.0"
        ));
        assert!(!select_after_update(
            Some("26.4-0.1.0"),
            &installed,
            "26.4.1-0.1.0"
        ));
        assert!(!select_after_update(
            Some("nightly-2026-12-19-aaaaaaa"),
            &installed,
            "nightly-26.4-2026-12-20-ccccccc"
        ));
        assert!(!select_after_update(
            Some("dev-2026-12-19-aaaaaaa"),
            &installed,
            "dev-26.4-2026-12-20-ccccccc"
        ));

        // Still advances within the same (GameLine, Channel) even when 26.4 is installed.
        assert!(select_after_update(
            Some("26.3-0.1.0"),
            &installed,
            "26.3-0.2.0"
        ));
        assert!(select_after_update(
            Some("26.4-0.1.0"),
            &installed,
            "26.4-0.2.0"
        ));
        assert!(select_after_update(
            Some("nightly-2026-12-19-aaaaaaa"),
            &installed,
            "nightly-26.3-2026-12-20-ddddddd"
        ));
        assert!(select_after_update(
            Some("dev-2026-12-19-aaaaaaa"),
            &installed,
            "dev-26.3-2026-12-20-ddddddd"
        ));
    }
}
