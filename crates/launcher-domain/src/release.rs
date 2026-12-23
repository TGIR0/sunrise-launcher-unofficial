//! One entry of a release feed, as GitHub publishes it.
use crate::GameLine;

/// A published build: the launcher's own releases and the game's, from the same feed shape.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub body: String,
    pub date: String,
    /// When it was published, `HH:MM` UTC (empty if GitHub didn't say).
    pub time: String,
    /// Full publication timestamp (`published_at`, RFC 3339; empty if GitHub didn't say).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub published_at: String,
    /// The preferred archive, or the SDK index if a game release has no player archive here.
    pub asset: Option<(String, u64)>,
    /// Published on GitHub as a pre-release. The rolling Nightly is normalized separately;
    /// updates are chosen by the profile's channel, not by this flag alone.
    pub prerelease: bool,
    /// The GitHub tag for signed pre-release builds: a Nightly's may differ from the installed
    /// `tag`; a Dev build uses the same exact tag for both.
    /// None for a release.
    pub nightly: Option<String>,
    /// Full 40-char commit SHA reported by GitHub (`target_commitish`), when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_commitish: Option<String>,
    /// What Sunrise's signed release index says beyond GitHub's fields; None from GitHub's API.
    #[serde(skip)]
    pub indexed: Option<IndexedBuild>,
}

/// A build's entry in the signed release index.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndexedBuild {
    /// SHA-256 of the release's `SHA256SUMS`.
    pub sums: String,
    pub sdk: IndexedSdk,
}

/// Which SDK slices the index vouches for, so a list of builds needs no request per build.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexedSdk {
    /// The release carries no `sdk.json`.
    Absent,
    /// The client targets this build can be installed for from its SDK.
    Targets(Vec<String>),
    /// Its SDK installs only with a newer launcher; the release itself says which.
    NeedsNewerLauncher,
    /// The index's SDK is not the one this build names (macOS is attaching): ask the release.
    Unresolved,
}

impl Release {
    /// The Minecraft game line this release belongs to, derived from its tag or channel tag.
    pub fn game_line(&self) -> Option<GameLine> {
        GameLine::of_tag(&self.tag).or_else(|| self.nightly.as_deref().and_then(GameLine::of_tag))
    }
}
