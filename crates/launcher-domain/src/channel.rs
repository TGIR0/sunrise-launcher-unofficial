//! The publication channel an instance follows, and the pure rules that order and classify builds.
//!
//! Anything that needs to know whether a tag or a release is Stable, Nightly or Dev, or which
//! published builds a channel offers, lives here. The two questions that read the launcher's
//! draft test-build mark stay in `instances`, because that mark is launcher state, not a pure type.

use crate::game_tags::{dev_date, is_game_tag};
use crate::nightly::date_of;
use crate::{GameLine, Release};
use serde::{Deserialize, Serialize};

/// Which builds an instance's "latest" follows. Missing in a saved instance: Nightly, so nobody
/// is moved to an older build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    #[default]
    Nightly,
    Dev,
}

impl Channel {
    /// Publication channels, not a classifier for arbitrary tags the player has on disk.
    pub fn of_release(release: &Release) -> Option<Self> {
        use sunrise_launcher_release_verify::{
            parse_build, parse_nightly_tag, Channel as SignedChannel,
        };
        match release.nightly.as_deref() {
            Some(tag) if parse_nightly_tag(tag).is_some_and(|n| n.date.is_none()) => {
                Some(Self::Nightly)
            }
            Some(tag) if release.prerelease && parse_build(SignedChannel::Dev, tag).is_some() => {
                Some(Self::Dev)
            }
            None if !release.prerelease && is_game_tag(&release.tag) => Some(Self::Stable),
            _ => None,
        }
    }

    /// Installed builds can be classified even if their releases have been pruned.
    pub fn of_build(tag: &str) -> Option<Self> {
        if date_of(tag).is_some() {
            Some(Self::Nightly)
        } else if dev_date(tag).is_some() {
            Some(Self::Dev)
        } else if is_game_tag(tag) {
            Some(Self::Stable)
        } else {
            None
        }
    }

    /// The downloadable releases on this channel, in catalogue order (newest first).
    pub fn builds(self, releases: &[Release]) -> impl Iterator<Item = &Release> {
        releases
            .iter()
            .filter(move |r| r.asset.is_some() && Self::of_release(r) == Some(self))
    }

    /// What an unpinned profile follows for now. Without a Stable download it plays Nightly
    /// without changing the saved channel; Stable takes over when one becomes available.
    pub fn following(self, releases: &[Release]) -> Self {
        if self == Self::Stable && self.builds(releases).next().is_none() {
            Self::Nightly
        } else {
            self
        }
    }

    /// The downloadable releases on this channel for `line`, in catalogue order (newest first).
    pub fn builds_for_line<'a>(
        self,
        line: &GameLine,
        releases: &'a [Release],
    ) -> impl Iterator<Item = &'a Release> + 'a {
        let line = line.clone();
        releases.iter().filter(move |r| {
            r.asset.is_some()
                && Self::of_release(r) == Some(self)
                && r.game_line().as_ref() == Some(&line)
        })
    }

    /// What an unpinned profile on `line` follows for now. Falls back from Stable to Nightly
    /// only when `line` has no Stable download.
    pub fn following_for_line(self, line: &GameLine, releases: &[Release]) -> Self {
        if self == Self::Stable && self.builds_for_line(line, releases).next().is_none() {
            Self::Nightly
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Channel;
    use crate::{GameLine, Release};

    fn release(tag: &str, prerelease: bool, nightly: Option<&str>) -> Release {
        Release {
            tag: tag.to_owned(),
            name: String::new(),
            body: String::new(),
            date: String::new(),
            time: String::new(),
            published_at: String::new(),
            asset: Some(("asset".to_owned(), 1)),
            prerelease,
            nightly: nightly.map(str::to_owned),
            target_commitish: None,
            indexed: None,
        }
    }

    #[test]
    fn classifies_tags_and_releases_by_channel() {
        assert_eq!(Channel::of_build("26.3-0.1.0"), Some(Channel::Stable));
        assert_eq!(Channel::of_build("26.4-0.1.0"), Some(Channel::Stable));
        assert_eq!(Channel::of_build("26.4.1-0.1.0"), Some(Channel::Stable));
        assert_eq!(
            Channel::of_build("nightly-2026-11-20-0c02067"),
            Some(Channel::Nightly)
        );
        assert_eq!(
            Channel::of_build("nightly-26.4-2026-12-20-1a2b3c4"),
            Some(Channel::Nightly)
        );
        assert_eq!(
            Channel::of_build("dev-2026-11-20-0c02067"),
            Some(Channel::Dev)
        );
        assert_eq!(
            Channel::of_build("dev-26.4.1-2026-12-20-2b3c4d5"),
            Some(Channel::Dev)
        );
        assert_eq!(Channel::of_build("26.3-0.1.0-rc1"), None);
        assert_eq!(
            Channel::of_release(&release("26.3-0.1.0", false, None)),
            Some(Channel::Stable)
        );
        assert_eq!(
            Channel::of_release(&release("26.4.1-0.1.0", false, None)),
            Some(Channel::Stable)
        );
        assert_eq!(
            Channel::of_release(&release("nightly", false, Some("nightly"))),
            Some(Channel::Nightly)
        );
        assert_eq!(
            Channel::of_release(&release(
                "nightly-26.4-2026-12-20-1a2b3c4",
                false,
                Some("nightly-26.4")
            )),
            Some(Channel::Nightly)
        );
        assert_eq!(
            Channel::of_release(&release(
                "dev-26.4-2026-12-20-1a2b3c4",
                true,
                Some("dev-26.4-2026-12-20-1a2b3c4")
            )),
            Some(Channel::Dev)
        );
        assert_eq!(
            Channel::of_release(&release("dev-26.4", true, Some("dev-26.4"))),
            None
        );
        assert_eq!(
            Channel::of_release(&release(
                "nightly-026.4-2026-12-20-1a2b3c4",
                false,
                Some("nightly-026.4")
            )),
            None
        );
        assert_eq!(
            Channel::of_release(&release(
                "nightly-2026-11-16-bbbbbbb",
                true,
                Some("nightly-2026-11-16")
            )),
            None
        );
        assert_eq!(
            Channel::of_release(&release(
                "nightly-26.4-2026-12-20-1a2b3c4",
                true,
                Some("nightly-26.4-2026-12-20")
            )),
            None
        );
    }

    #[test]
    fn stable_falls_back_to_nightly_without_a_download() {
        let stable = release("26.3-0.1.0", false, None);
        assert_eq!(Channel::Stable.following(&[]), Channel::Nightly);
        assert_eq!(
            Channel::Stable.following(std::slice::from_ref(&stable)),
            Channel::Stable
        );
    }

    #[test]
    fn builds_and_following_isolate_26_3_26_4_and_26_4_1() {
        let l263 = GameLine::parse("26.3").unwrap();
        let l264 = GameLine::parse("26.4").unwrap();
        let l2641 = GameLine::parse("26.4.1").unwrap();
        let mut no_asset = release("26.4-0.2.0", false, None);
        no_asset.asset = None;
        let catalogue = vec![
            release("26.3-0.1.0", false, None),
            no_asset,
            release("26.4.1-0.1.0", false, None),
            release("nightly-2026-12-20-0c02067", false, Some("nightly")),
            release(
                "nightly-26.3-2026-12-20-0c02067",
                false,
                Some("nightly-26.3"),
            ),
            release(
                "nightly-26.4-2026-12-20-1a2b3c4",
                false,
                Some("nightly-26.4"),
            ),
            release(
                "nightly-26.4.1-2026-12-20-2b3c4d5",
                false,
                Some("nightly-26.4.1"),
            ),
            release(
                "dev-2026-12-20-0c02067",
                true,
                Some("dev-2026-12-20-0c02067"),
            ),
            release(
                "dev-26.4-2026-12-20-1a2b3c4",
                true,
                Some("dev-26.4-2026-12-20-1a2b3c4"),
            ),
            release(
                "dev-26.4.1-2026-12-20-2b3c4d5",
                true,
                Some("dev-26.4.1-2026-12-20-2b3c4d5"),
            ),
        ];
        let tags = |channel: Channel, line: &GameLine| -> Vec<&str> {
            channel
                .builds_for_line(line, &catalogue)
                .map(|r| r.tag.as_str())
                .collect()
        };
        assert_eq!(tags(Channel::Stable, &l263), vec!["26.3-0.1.0"]);
        assert!(tags(Channel::Stable, &l264).is_empty());
        assert_eq!(tags(Channel::Stable, &l2641), vec!["26.4.1-0.1.0"]);
        assert_eq!(
            tags(Channel::Nightly, &l263),
            vec![
                "nightly-2026-12-20-0c02067",
                "nightly-26.3-2026-12-20-0c02067"
            ]
        );
        assert_eq!(
            tags(Channel::Nightly, &l264),
            vec!["nightly-26.4-2026-12-20-1a2b3c4"]
        );
        assert_eq!(
            tags(Channel::Nightly, &l2641),
            vec!["nightly-26.4.1-2026-12-20-2b3c4d5"]
        );
        assert_eq!(tags(Channel::Dev, &l263), vec!["dev-2026-12-20-0c02067"]);
        assert_eq!(
            tags(Channel::Dev, &l264),
            vec!["dev-26.4-2026-12-20-1a2b3c4"]
        );
        assert_eq!(
            tags(Channel::Dev, &l2641),
            vec!["dev-26.4.1-2026-12-20-2b3c4d5"]
        );
        assert_eq!(
            Channel::Stable.following_for_line(&l263, &catalogue),
            Channel::Stable
        );
        assert_eq!(
            Channel::Stable.following_for_line(&l264, &catalogue),
            Channel::Nightly
        );
        assert_eq!(
            Channel::Stable.following_for_line(&l2641, &catalogue),
            Channel::Stable
        );
        assert_eq!(
            Channel::Dev.following_for_line(&l264, &catalogue),
            Channel::Dev
        );
    }
}
