//! Game releases have their own tags. The launcher's `vX.Y.Z` feed is separate.
use crate::{nightly, GameLine};
use std::cmp::Ordering;
use sunrise_launcher_release_verify::{parse_build, parse_nightly_tag, Channel};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum GameOrder<'a> {
    Other,
    Stable(GameLine, [u64; 3]),
    Dev(&'a str),
    Nightly(&'a str),
    CurrentNightly,
}

fn stable(tag: &str) -> Option<(GameOrder<'_>, &str)> {
    let (game, version) = tag.split_once('-')?;
    let game = GameLine::parse(game)?;
    let semver = semver::Version::parse(version).ok()?;
    if !semver.pre.is_empty() || !semver.build.is_empty() {
        return None;
    }
    Some((
        GameOrder::Stable(game, [semver.major, semver.minor, semver.patch]),
        version,
    ))
}

/// The release version of a stable game tag, separate from the Minecraft version before it.
pub fn stable_version(tag: &str) -> Option<&str> {
    stable(tag).map(|(_, version)| version)
}

pub fn is_game_tag(tag: &str) -> bool {
    stable(tag).is_some()
}

/// The UTC build day from a valid legacy or versioned Dev build tag.
pub fn dev_date(tag: &str) -> Option<&str> {
    parse_build(Channel::Dev, tag).map(|build| build.date)
}

/// Catalogue / installed display order, not an update policy. Old installed builds remain
/// visible but are not interpreted as historical dates or semver.
pub fn compare_game_versions(a: &str, b: &str) -> Ordering {
    fn order(tag: &str) -> GameOrder<'_> {
        if parse_nightly_tag(tag).is_some_and(|nightly| nightly.date.is_none()) {
            GameOrder::CurrentNightly
        } else if let Some(date) = nightly::date_of(tag) {
            GameOrder::Nightly(date)
        } else if let Some(date) = dev_date(tag) {
            GameOrder::Dev(date)
        } else {
            stable(tag).map_or(GameOrder::Other, |(order, _)| order)
        }
    }
    order(a).cmp(&order(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_game_tag_has_two_numbered_versions_and_no_suffix() {
        for (tag, version) in [
            ("26.3-0.1.0", "0.1.0"),
            ("26.4-0.1.0", "0.1.0"),
            ("26.4.1-0.1.0", "0.1.0"),
            ("26.3.1-1.40.2", "1.40.2"),
        ] {
            assert_eq!(stable_version(tag), Some(version));
            assert!(is_game_tag(tag));
        }
        for tag in [
            "v2026.10.13",
            "v1.1.3",
            "nightly",
            "nightly-26.4",
            "26.3-0.1.0-rc.1",
            "26.3-0.1.0+build",
            "26.3-0.01.0",
            "26.3-0.1",
            "26.3-0.1.0.0",
            "026.3-0.1.0",
            "26.04-0.1.0",
            "26.4.1.2-0.1.0",
            "26-0.1.0",
            "26..3-0.1.0",
            "26.a-0.1.0",
            "26.+3-0.1.0",
            " 26.3-0.1.0",
        ] {
            assert!(!is_game_tag(tag), "{tag}");
        }
    }

    #[test]
    fn dev_date_and_rolling_nightly_ordering_support_versioned_tags() {
        assert_eq!(dev_date("dev-2026-12-20-0c02067"), Some("2026-12-20"));
        assert_eq!(dev_date("dev-26.4-2026-12-20-1a2b3c4"), Some("2026-12-20"));
        assert_eq!(
            dev_date("dev-26.4.1-2026-12-20-2b3c4d5"),
            Some("2026-12-20")
        );
        assert_eq!(dev_date("dev-026.4-2026-12-20-1a2b3c4"), None);
        assert_eq!(dev_date("dev-26.4.1.2-2026-12-20-1a2b3c4"), None);
        assert_eq!(
            compare_game_versions("nightly", "nightly-26.4"),
            Ordering::Equal
        );
        assert_eq!(
            compare_game_versions("nightly-26.4-2026-12-20-1a2b3c4", "nightly-26.4"),
            Ordering::Less
        );
        assert_eq!(
            compare_game_versions("dev-26.4-2026-12-20-1a2b3c4", "nightly-26.4-2026-12-19"),
            Ordering::Less
        );
        assert_eq!(
            compare_game_versions("26.4-0.1.0", "dev-26.4-2026-12-20-1a2b3c4"),
            Ordering::Less
        );
    }

    #[test]
    fn stable_order_is_game_version_then_numeric_semver() {
        let tags = [
            "26.3-0.1.0",
            "26.3-0.1.1",
            "26.3-0.1.10",
            "26.3-0.9.0",
            "26.3.1-0.1.0",
            "26.4-0.1.0",
            "26.4.1-0.1.0",
            "26.10-0.1.0",
        ];
        for (i, old) in tags.iter().enumerate() {
            assert_eq!(compare_game_versions(old, old), Ordering::Equal);
            for new in &tags[i + 1..] {
                assert_eq!(compare_game_versions(old, new), Ordering::Less);
                assert_eq!(compare_game_versions(new, old), Ordering::Greater);
            }
        }
        assert_eq!(
            compare_game_versions("v2026.10.13", "v0.2.0"),
            Ordering::Equal
        );
    }

    #[test]
    fn stable_parsing_and_ordering_match_game_line_beyond_u64() {
        let huge = "18446744073709551616";
        let huger = "999999999999999999999999";
        let lines = [
            "26.3",
            "26.3.0",
            "26.3.1",
            "26.4",
            "26.4.1",
            "26.10",
            &format!("26.{huge}"),
            &format!("26.{huge}.1"),
            &format!("{huger}.0"),
        ];
        for line in &lines {
            assert!(GameLine::parse(line).is_some(), "{line}");
            let tag = format!("{line}-0.1.0");
            assert!(is_game_tag(&tag), "{tag}");
            assert_eq!(stable_version(&tag), Some("0.1.0"));
        }
        for (i, older_line) in lines.iter().enumerate() {
            let older_parsed = GameLine::parse(older_line).unwrap();
            let older_tag = format!("{older_line}-0.1.0");
            for newer_line in &lines[i + 1..] {
                let newer_parsed = GameLine::parse(newer_line).unwrap();
                let newer_tag = format!("{newer_line}-0.1.0");
                assert_eq!(older_parsed.cmp(&newer_parsed), Ordering::Less);
                assert_eq!(
                    compare_game_versions(&older_tag, &newer_tag),
                    Ordering::Less,
                    "{older_tag} < {newer_tag}"
                );
                assert_eq!(
                    compare_game_versions(&newer_tag, &older_tag),
                    Ordering::Greater,
                    "{newer_tag} > {older_tag}"
                );
            }
        }
        for bad in ["026.3", "26.04", "26.4.01", "26.4.1.2", "26", ""] {
            assert_eq!(GameLine::parse(bad), None, "{bad}");
            let tag = format!("{bad}-0.1.0");
            assert!(!is_game_tag(&tag), "{tag}");
            assert_eq!(stable_version(&tag), None);
        }
    }
}
