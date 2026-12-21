//! Validated Minecraft game line identifiers (`"26.3"`, `"26.4"`, `"26.4.1"`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;
use std::fmt;
use sunrise_launcher_release_verify::{is_game_version, tag_game_line, LEGACY_GAME_LINE};

/// A validated 2- or 3-part Minecraft game line (`26.3`, `26.4`, `26.4.1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GameLine(String);

impl GameLine {
    /// Game line implied by pre-multiline unversioned Nightly and Dev tags.
    pub const LEGACY: &'static str = LEGACY_GAME_LINE;

    /// Returns the legacy [`Self::LEGACY`] (`"26.3"`) game line.
    pub fn legacy() -> Self {
        Self(Self::LEGACY.to_owned())
    }

    /// Parses a validated 2- or 3-part Minecraft version without leading zeros.
    pub fn parse(text: &str) -> Option<Self> {
        is_game_version(text).then(|| Self(text.to_owned()))
    }

    /// Derives the game line carried by a stable, Nightly, or Dev tag.
    pub fn of_tag(tag: &str) -> Option<Self> {
        tag_game_line(tag).and_then(Self::parse)
    }

    /// Returns the canonical string form of this game line.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for GameLine {
    fn default() -> Self {
        Self::legacy()
    }
}

impl fmt::Display for GameLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for GameLine {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

fn cmp_decimal(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn split_parts(version: &str) -> (&str, &str, Option<&str>) {
    let mut parts = version.split('.');
    let major = parts.next().unwrap_or_default();
    let minor = parts.next().unwrap_or_default();
    let patch = parts.next();
    (major, minor, patch)
}

impl PartialOrd for GameLine {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for GameLine {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a1, a2, a3) = split_parts(&self.0);
        let (b1, b2, b3) = split_parts(&other.0);
        cmp_decimal(a1, b1)
            .then_with(|| cmp_decimal(a2, b2))
            .then_with(|| match (a3, b3) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Less,
                (Some(_), None) => Ordering::Greater,
                (Some(a), Some(b)) => cmp_decimal(a, b),
            })
    }
}

impl Serialize for GameLine {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for GameLine {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid game line: {raw:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::GameLine;
    use std::cmp::Ordering;

    #[test]
    fn parses_valid_and_rejects_invalid_game_lines() {
        assert_eq!(GameLine::legacy().as_str(), "26.3");
        assert_eq!(GameLine::default(), GameLine::legacy());
        for valid in ["26.3", "26.4", "26.4.1", "26.0", "1.21.4", "0.1"] {
            let line = GameLine::parse(valid).unwrap();
            assert_eq!(line.as_str(), valid);
            assert_eq!(line.as_ref(), valid);
            assert_eq!(line.to_string(), valid);
        }
        for invalid in [
            "026.4", "26.04", "26.4.01", "26.4.1.2", "26", "../26.4", "v26.4", "",
        ] {
            assert_eq!(GameLine::parse(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn derives_game_line_from_tags() {
        for (tag, expected) in [
            ("26.3-0.1.0", Some("26.3")),
            ("26.4-0.1.0", Some("26.4")),
            ("26.4.1-0.1.0", Some("26.4.1")),
            ("nightly", Some("26.3")),
            ("nightly-2026-12-20", Some("26.3")),
            ("nightly-2026-12-20-0c02067", Some("26.3")),
            ("nightly-26.4", Some("26.4")),
            ("nightly-26.4-2026-12-20", Some("26.4")),
            ("nightly-26.4-2026-12-20-1a2b3c4", Some("26.4")),
            ("dev-2026-12-20-0c02067", Some("26.3")),
            ("dev-26.4.1-2026-12-20-2b3c4d5", Some("26.4.1")),
            ("v2026.10.19", None),
            ("sdk-1a2b3c4000000000000000000000000000000002", None),
            ("026.4-0.1.0", None),
        ] {
            assert_eq!(
                GameLine::of_tag(tag).as_ref().map(GameLine::as_str),
                expected,
                "{tag}"
            );
        }
    }

    #[test]
    fn orders_numerically_like_game_tags() {
        let lines: Vec<GameLine> = [
            "1.21.4", "26.3", "26.3.0", "26.3.1", "26.4", "26.4.1", "26.10",
        ]
        .into_iter()
        .map(|s| GameLine::parse(s).unwrap())
        .collect();
        for (i, older) in lines.iter().enumerate() {
            assert_eq!(older.cmp(older), Ordering::Equal);
            for newer in &lines[i + 1..] {
                assert_eq!(older.cmp(newer), Ordering::Less, "{older} < {newer}");
                assert_eq!(newer.cmp(older), Ordering::Greater, "{newer} > {older}");
            }
        }
    }

    #[test]
    fn serde_round_trips_and_rejects_malformed_values() {
        let line = GameLine::parse("26.4.1").unwrap();
        let json = serde_json::to_string(&line).unwrap();
        assert_eq!(json, "\"26.4.1\"");
        assert_eq!(serde_json::from_str::<GameLine>(&json).unwrap(), line);
        for bad in ["\"026.4\"", "\"26.4.1.2\"", "\"../26.4\"", "\"\"", "42"] {
            assert!(serde_json::from_str::<GameLine>(bad).is_err(), "{bad}");
        }
    }
}
