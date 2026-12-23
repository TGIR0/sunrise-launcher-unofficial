//! The release index in the shape of GitHub's release list, which the rest of the launcher reads.
use crate::backend::{LAUNCHER_REPO, VERSION};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use sunrise_launcher_domain::{IndexedBuild, IndexedSdk};
use sunrise_launcher_release_verify::index::{Build, ReleaseFacts, ReleaseIndex};
use sunrise_launcher_sdk::Kind;

/// The `sunrise-release.json` contract this launcher installs.
const CONTRACT: u32 = 1;

/// This launcher's version, as an install compares it with a release's `launcher_min`.
pub(super) fn this_launcher() -> Option<semver::Version> {
    semver::Version::parse(VERSION)
        .or_else(|_| semver::Version::parse(env!("CARGO_PKG_VERSION")))
        .ok()
}

/// Every build, and whether its channel is a pre-release one.
fn builds(index: &ReleaseIndex) -> impl Iterator<Item = (&Build, bool)> {
    index.lines.iter().flat_map(|line| {
        [
            (&line.stable, false),
            (&line.nightly, true),
            (&line.dev, true),
        ]
        .into_iter()
        .flat_map(|(channel, prerelease)| {
            channel.builds.iter().map(move |build| (build, prerelease))
        })
    })
}

/// The game's builds as release rows, and the tags whose SDK `launcher` is too old to install from.
pub(super) fn game<'a>(
    index: &'a ReleaseIndex,
    launcher: Option<&semver::Version>,
) -> (Vec<Value>, Vec<&'a str>) {
    let mut too_new = Vec::new();
    let rows = builds(index)
        .map(|(build, prerelease)| {
            let mut sdk = sdk_of(index, build);
            if sdk != IndexedSdk::Absent && !installs(build.release.as_ref(), launcher) {
                too_new.push(build.tag.as_str());
                sdk = IndexedSdk::Targets(Vec::new());
            }
            json!({
                "tag_name": build.tag,
                "name": build.title,
                "draft": false,
                "prerelease": prerelease,
                "published_at": build.published,
                "target_commitish": build.commit,
                "assets": assets(&build.assets),
                "body": "",
                "indexed": IndexedBuild { sums: build.sums.clone(), sdk },
            })
        })
        .collect();
    (rows, too_new)
}

/// The launcher releases its own repository holds too, as release rows of that repository.
pub(super) fn launcher(index: &ReleaseIndex) -> Vec<Value> {
    let releases = index.launcher.releases.iter();
    releases
        .filter_map(|release| {
            let mirror = release.mirror.as_ref()?;
            (mirror.repository == LAUNCHER_REPO).then(|| {
                json!({
                    "tag_name": mirror.tag,
                    "name": format!("Sunrise Launcher {}", release.version),
                    "draft": false,
                    "prerelease": false,
                    "published_at": release.published,
                    "assets": assets(&release.assets),
                    "body": "",
                })
            })
        })
        .collect()
}

/// The SHA-256 of `SHA256SUMS` of build `tag` as published under `source`.
pub(super) fn sums(index: &ReleaseIndex, source: &str, tag: &str) -> Option<String> {
    builds(index)
        .find(|(build, _)| build.tag == source && build.build == tag)
        .map(|(build, _)| build.sums.clone())
}

fn assets(files: &BTreeMap<String, u64>) -> Vec<Value> {
    files
        .iter()
        .map(|(name, size)| json!({"name": name, "size": size}))
        .collect()
}

/// Whether an install of a release with these facts passes this launcher's contract and version check.
fn installs(facts: Option<&ReleaseFacts>, launcher: Option<&semver::Version>) -> bool {
    let Some(facts) = facts else { return true };
    let required = semver::Version::parse(&facts.launcher_min).ok();
    facts.contract == CONTRACT
        && required
            .zip(launcher)
            .is_some_and(|(required, launcher)| *launcher >= required)
}

/// The client targets whose SDK holds everything a game install takes from it (`sdk_cache/game.rs::game_slices`).
fn sdk_of(index: &ReleaseIndex, build: &Build) -> IndexedSdk {
    let Some(digest) = &build.sdk else {
        return IndexedSdk::Absent;
    };
    let Some(sdk) = index
        .sdks
        .iter()
        .find(|sdk| sdk.commit == build.commit && sdk.index == *digest)
    else {
        return IndexedSdk::Unresolved;
    };
    let complete = |kinds: &[String]| {
        [Kind::Runtime, Kind::Programs]
            .iter()
            .all(|needed| kinds.iter().any(|kind| kind == needed.name()))
    };
    IndexedSdk::Targets(
        sdk.targets
            .iter()
            .filter(|(target, kinds)| !target.ends_with("-server") && complete(kinds))
            .map(|(target, _)| target.clone())
            .collect(),
    )
}
