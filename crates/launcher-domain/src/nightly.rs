//! Nightly version names carry their UTC build day; the rest of the launcher reads that day for
//! ordering and display, so the rule lives beside the ordering that uses it.
use sunrise_launcher_release_verify::nightly_date;

/// The date of a legacy or versioned nightly version/tag, or None for any other version.
pub fn date_of(version: &str) -> Option<&str> {
    nightly_date(version)
}

/// A `YYYY-MM-DD` day.
pub fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.chars().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_comes_from_a_dated_nightly_version_only() {
        for (tag, expected) in [
            ("nightly-2026-10-28-0c02067", Some("2026-10-28")),
            ("nightly-2026-10-28", Some("2026-10-28")),
            ("nightly-26.3-2026-12-20-0c02067", Some("2026-12-20")),
            ("nightly-26.4-2026-12-20-1a2b3c4", Some("2026-12-20")),
            ("nightly-26.4-2026-12-20", Some("2026-12-20")),
            ("nightly-26.4.1-2026-12-20-2b3c4d5", Some("2026-12-20")),
            ("nightly-26.4.1-2026-12-20", Some("2026-12-20")),
        ] {
            assert_eq!(date_of(tag), expected, "{tag}");
        }
        for other in [
            "nightly",
            "nightly-26.4",
            "nightly-2026-10-2",
            "nightly-26-10-28-0c02067",
            "nightly-026.4-2026-12-20-1a2b3c4",
            "nightly-26.04-2026-12-20",
            "nightly-26.4.1.2-2026-12-20-1a2b3c4",
            "dev-2026-10-28-0c02067",
            "dev-26.4-2026-12-20-1a2b3c4",
            "26.3-0.1.0",
            "",
        ] {
            assert_eq!(date_of(other), None, "{other}");
        }
    }
}
