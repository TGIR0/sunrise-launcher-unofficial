//! Resolve a published release's channel or exact installed version.
use super::{installation::ReleasePins, Release, RELEASE_FILE};
use chrono::NaiveDate;
use std::{cmp::Ordering, collections::BTreeMap};
use sunrise_launcher_domain::GameLine;
use sunrise_launcher_release_verify::{
    channel_tag_for, check_game_version, is_build, is_game_version, parse_build, parse_nightly_tag,
    requires_release_file, tag_game_line, Channel,
};

/// Authenticated release metadata extracted from a verified `sunrise-release.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VerifiedReleaseFacts {
    pub(crate) build: String,
    pub(crate) commit: String,
    pub(crate) version_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseFactsError(String);

impl std::fmt::Display for ReleaseFactsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<ReleaseFactsError> for String {
    fn from(error: ReleaseFactsError) -> Self {
        error.0
    }
}

/// Validates a signed `sunrise-release.json` payload against S3 contract v1.
pub(crate) fn verify_release_facts(
    source: &str,
    tag: &str,
    bytes: &[u8],
    expected_commit: Option<&str>,
) -> Result<VerifiedReleaseFacts, ReleaseFactsError> {
    #[derive(serde::Deserialize)]
    struct RawFacts {
        contract: u32,
        #[serde(default)]
        launcher_min: Option<String>,
        channel: String,
        build: String,
        commit: String,
        version_id: String,
        #[serde(default)]
        branch: Option<String>,
    }
    let facts: RawFacts = serde_json::from_slice(bytes)
        .map_err(|e| ReleaseFactsError(format!("{RELEASE_FILE}: {e}")))?;
    if facts.contract != 1 {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: unsupported contract {} (update the launcher)",
            facts.contract
        )));
    }
    check_facts_launcher_min(source, tag, facts.launcher_min.as_deref())?;
    if !is_game_version(&facts.version_id) {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: invalid version_id {:?}",
            facts.version_id
        )));
    }
    if let Some(expected_mc) = tag_game_line(tag) {
        if tag_game_line(source) != Some(expected_mc) {
            return Err(ReleaseFactsError(format!(
                "{source} does not match Minecraft {expected_mc} for {tag}"
            )));
        }
        check_game_version(tag, expected_mc, &facts.version_id).map_err(ReleaseFactsError)?;
    }
    let channel = Channel::of(source);
    let expected_channel = match channel {
        Some(Channel::Nightly) => "nightly",
        Some(Channel::Dev) => "dev",
        None => "stable",
    };
    if facts.channel != expected_channel {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: channel {:?} does not match {expected_channel:?}",
            facts.channel
        )));
    }
    if facts.build != tag {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: build {:?} does not match {tag:?}",
            facts.build
        )));
    }
    check_facts_commit(source, tag, channel, &facts.commit, expected_commit)?;
    if let Some(branch) = facts.branch.as_deref() {
        check_facts_branch(channel, &facts.version_id, branch)?;
    }
    Ok(VerifiedReleaseFacts {
        build: facts.build,
        commit: facts.commit,
        version_id: facts.version_id,
    })
}

fn check_facts_launcher_min(
    source: &str,
    tag: &str,
    launcher_min: Option<&str>,
) -> Result<(), ReleaseFactsError> {
    let Some(required_raw) = launcher_min else {
        if requires_release_file(source, tag) {
            return Err(ReleaseFactsError(format!(
                "{RELEASE_FILE}: missing launcher_min"
            )));
        }
        return Ok(());
    };
    let required = semver::Version::parse(required_raw).map_err(|_| {
        ReleaseFactsError(format!(
            "{RELEASE_FILE}: invalid launcher_min {required_raw:?}"
        ))
    })?;
    let current = semver::Version::parse(super::VERSION)
        .or_else(|_| semver::Version::parse(env!("CARGO_PKG_VERSION")))
        .map_err(|e| ReleaseFactsError(format!("invalid launcher version: {e}")))?;
    if current < required {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: requires Sunrise Launcher {required} or newer (current {current})"
        )));
    }
    Ok(())
}

fn check_facts_commit(
    source: &str,
    tag: &str,
    channel: Option<Channel>,
    commit: &str,
    expected_commit: Option<&str>,
) -> Result<(), ReleaseFactsError> {
    if !full_commit(commit) {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: invalid commit {commit:?}"
        )));
    }
    if let Some(expected) = expected_commit {
        if commit != expected {
            return Err(ReleaseFactsError(format!(
                "{RELEASE_FILE}: commit {commit} does not match {expected}"
            )));
        }
    }
    let Some(channel) = channel else {
        return Ok(());
    };
    let parsed = parse_build(channel, tag).ok_or_else(|| {
        ReleaseFactsError(format!("{tag:?} is not a valid {} build", channel.tag()))
    })?;
    let source_ok = match channel {
        Channel::Dev => source == tag,
        Channel::Nightly => parse_nightly_tag(source).is_some_and(|src| {
            src.game == parsed.game && (src.date.is_none() || src.date == Some(parsed.date))
        }),
    };
    if !source_ok || !commit.starts_with(parsed.commit) {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: commit {commit} does not match {source}/{tag}"
        )));
    }
    Ok(())
}

fn check_facts_branch(
    channel: Option<Channel>,
    version_id: &str,
    branch: &str,
) -> Result<(), ReleaseFactsError> {
    let allowed = match channel {
        Some(Channel::Nightly) => branch == "main" || branch == format!("nightly/{version_id}"),
        Some(Channel::Dev) => branch == "main" || branch == format!("dev/{version_id}"),
        None => branch == format!("release/{version_id}"),
    };
    if !allowed {
        return Err(ReleaseFactsError(format!(
            "{RELEASE_FILE}: branch {branch:?} is not allowed for {version_id}"
        )));
    }
    Ok(())
}

/// Why a release can't be read by its exact tag, as shown to the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LookupError(String);

impl std::fmt::Display for LookupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<LookupError> for String {
    fn from(error: LookupError) -> Self {
        error.0
    }
}

/// The published build `tag` with this platform's file, listed or not; None when no release has that tag.
pub(crate) fn exact_release(tag: &str) -> Result<Option<Release>, LookupError> {
    let rows = super::release_rows_for_build(tag).map_err(|e| LookupError(e.into()))?;
    exact_release_in(
        &rows,
        tag,
        &super::Settings::load(),
        &crate::native_mods::sdk_cache::Base::from_env(),
        &sunrise_launcher_release_verify::trusted_keys_for(super::GAME_REPO),
    )
}

fn exact_release_in(
    rows: &[serde_json::Value],
    tag: &str,
    settings: &super::Settings,
    base: &crate::native_mods::sdk_cache::Base,
    keys: &[sunrise_launcher_release_verify::PublicKey],
) -> Result<Option<Release>, LookupError> {
    let Some(mut release) = super::explicit_candidate(rows, tag, settings) else {
        return Ok(None);
    };
    let architecture = super::selected_game_architecture(settings);
    if let Some(target) = super::installation::sdk_target(architecture) {
        super::check_sdk_offer_strict(&mut release, target, base, keys).map_err(LookupError)?;
    }
    if release.asset.is_none() {
        return Err(LookupError(crate::i18n::trf(
            "{tag} has no build for this platform.",
            &[("tag", tag)],
        )));
    }
    Ok(Some(release))
}

/// Look up an explicit Dev build by its exact tag, listed or not, or return None
/// for a different channel. Its title and SHA256SUMS.v2.sig must both name that exact build.
pub(super) fn dev(tag: &str) -> Result<Option<Release>, String> {
    if Channel::of(tag) != Some(Channel::Dev) {
        return Ok(None);
    }
    if !is_build(Channel::Dev, tag) {
        return Err(crate::i18n::trf(
            "{tag} is not a full Dev tag (dev-<date>-<commit>).",
            &[("tag", tag)],
        ));
    }
    let missing = || crate::i18n::trf("No Sunrise Dev build is tagged {tag}.", &[("tag", tag)]);
    let rows = dev_rows(tag, crate::draft_releases::release, super::release_rows_for)?;
    let settings = super::Settings::load();
    let assets = super::game_assets_for(
        std::env::consts::OS,
        super::native_windows_architecture(),
        std::env::consts::ARCH,
        settings.game_architecture,
    );
    let (asset, fallback) = assets
        .map_or((super::ASSET, super::GAME_FALLBACK), |(asset, fallback)| {
            (Some(asset), fallback)
        });
    let target = super::installation::sdk_target(super::selected_game_architecture(&settings));
    let mut dev = dev_in(
        &rows,
        tag,
        &[asset, fallback, target.map(|_| sunrise_launcher_sdk::INDEX)],
    )
    .ok_or_else(missing)?;
    if let Some(target) = target {
        super::check_sdk_offer_strict(
            &mut dev,
            target,
            &crate::native_mods::sdk_cache::Base::from_env(),
            &sunrise_launcher_release_verify::trusted_keys_for(super::GAME_REPO),
        )?;
    }
    Ok(Some(dev))
}

/// The rows to find Dev build `tag` in: its draft alone while drafts are in use, else the published ones.
fn dev_rows<D: Into<String>, P: Into<String>>(
    tag: &str,
    draft: impl FnOnce(&str) -> Result<Option<serde_json::Value>, D>,
    published: impl FnOnce(&str) -> Result<Vec<serde_json::Value>, P>,
) -> Result<Vec<serde_json::Value>, LookupError> {
    match draft(tag).map_err(|e| LookupError(e.into()))? {
        Some(draft) => Ok(vec![draft]),
        None => published(tag).map_err(|e| LookupError(e.into())),
    }
}

/// The Dev build tagged `tag` in `list`.
fn dev_in(list: &[serde_json::Value], tag: &str, assets: &[Option<&str>]) -> Option<Release> {
    let keep = |tag: &str| Channel::of(tag) == Some(Channel::Dev);
    let mut dev = super::parse_releases(list, assets, keep)
        .into_iter()
        .find(|r| r.tag == tag && r.prerelease)?;
    let commit_ok = dev.target_commitish.as_deref().is_none_or(|tc| {
        parse_build(Channel::Dev, tag).is_some_and(|b| full_commit(tc) && tc.starts_with(b.commit))
    });
    if !commit_ok {
        return None;
    }
    // Its GitHub tag is its version: its files are there, and it installs and verifies as that.
    dev.nightly = Some(dev.tag.clone());
    Some(dev)
}

pub(super) fn by_tag<'a>(releases: &'a [Release], tag: &str) -> Option<&'a Release> {
    releases
        .iter()
        .find(|release| release.tag == tag || release.nightly.as_deref() == Some(tag))
}

fn dated_source_for_rolling(source: &str, tag: &str) -> Option<String> {
    let src = parse_nightly_tag(source).filter(|n| n.date.is_none())?;
    let build = parse_build(Channel::Nightly, tag).filter(|b| b.game == src.game)?;
    Some(format!(
        "{}-{}",
        channel_tag_for(Channel::Nightly, build.game),
        build.date
    ))
}

fn exact_pins_in(list: &[serde_json::Value], source: &str, tag: &str) -> Option<ReleasePins> {
    let releases = super::exact_game_releases_with(list, &[]);
    let dated = dated_source_for_rolling(source, tag);
    let pick = |wanted_source: &str| {
        releases
            .iter()
            .find(|r| {
                r.tag == tag && r.nightly.as_deref().unwrap_or(r.tag.as_str()) == wanted_source
            })
            .map(ReleasePins::of)
            .filter(|pins| {
                Channel::of(tag).is_none_or(|ch| {
                    pins.commit.as_deref().is_some_and(|commit| {
                        full_commit(commit)
                            && parse_build(ch, tag).is_some_and(|b| commit.starts_with(b.commit))
                    })
                })
            })
    };
    pick(source).or_else(|| dated.as_deref().and_then(pick))
}

/// Looks up a release's published full commit for an exact source and tag.
pub(crate) fn exact_commit_for(source: &str, tag: &str) -> Option<String> {
    exact_pins_for(source, tag)?.commit
}

/// Looks up what the release list says an exact source and tag must hold.
pub(crate) fn exact_pins_for(source: &str, tag: &str) -> Option<ReleasePins> {
    exact_pins_with(
        source,
        tag,
        dev,
        super::release_list,
        super::release_rows_for,
    )
}

fn exact_pins_with<D: std::fmt::Display, E: std::fmt::Display>(
    source: &str,
    tag: &str,
    dev: impl FnOnce(&str) -> Result<Option<Release>, D>,
    list: impl FnOnce() -> Result<Vec<serde_json::Value>, E>,
    exact: impl FnOnce(&str) -> Result<Vec<serde_json::Value>, E>,
) -> Option<ReleasePins> {
    if Channel::of(tag) == Some(Channel::Dev) {
        return logged(tag, dev(tag))?.as_ref().map(ReleasePins::of);
    }
    let listed = logged(tag, list()).and_then(|rows| exact_pins_in(&rows, source, tag));
    if listed.is_some() {
        return listed;
    }
    // A release missing from the list can still exist, under its dated tag if the rolling one moved on.
    let dated = dated_source_for_rolling(source, tag);
    let rows = logged(tag, exact(dated.as_deref().unwrap_or(source)))?;
    let pins = exact_pins_in(&rows, source, tag);
    if pins.is_none() {
        crate::elog!("{tag}: no release published under {source} gives its commit and checksums");
    }
    pins
}

fn logged<T, E: std::fmt::Display>(tag: &str, found: Result<T, E>) -> Option<T> {
    found
        .inspect_err(|error| {
            let detail = crate::launcher_log::safe_error(&error.to_string());
            crate::elog!("{tag}: couldn't look up its published release: {detail}");
        })
        .ok()
}

/// Resolves the authenticated dated Nightly copy carrying `file` for a rotated rolling source.
pub(crate) fn exact_dated_nightly(
    source: &str,
    tag: &str,
    file: &str,
    requested: Option<super::GameArchitecture>,
) -> Option<Release> {
    let dated = dated_source_for_rolling(source, tag)?;
    let list = logged(tag, super::release_rows_for(&dated))?;
    let mut release = super::exact_game_releases_with(&list, &[Some(file)])
        .into_iter()
        .find(|r| {
            r.tag == tag && r.nightly.as_deref() == Some(dated.as_str()) && r.asset.is_some()
        })?;
    if file == sunrise_launcher_sdk::INDEX {
        let target = super::installation::sdk_target(requested)?;
        let offer = super::check_sdk_offer_strict(
            &mut release,
            target,
            &crate::native_mods::sdk_cache::Base::from_env(),
            &sunrise_launcher_release_verify::trusted_keys_for(super::GAME_REPO),
        );
        logged(tag, offer)?;
        release.asset.as_ref()?;
    }
    Some(release)
}

/// The commit `target_commitish` binds `source` to: GitHub can keep a branch name there for a Stable, which binds nothing.
pub(crate) fn release_commit<'a>(
    source: &str,
    target_commitish: Option<&'a str>,
) -> Option<&'a str> {
    target_commitish.filter(|commit| Channel::of(source).is_some() || full_commit(commit))
}

/// Whether `tag`'s signed [`RELEASE_FILE`] alone names its commit: a Stable's is signed for exactly its own tag.
pub(crate) fn signed_facts_name_commit(source: &str, tag: &str) -> bool {
    source == tag && Channel::of(source).is_none()
}

/// Whether `tag` can't be verified without the full commit its release was published for.
pub(crate) fn needs_release_commit(source: &str, tag: &str) -> bool {
    requires_release_file(source, tag) && !signed_facts_name_commit(source, tag)
}

/// Best local commit identity for a Nightly or Dev build. Without installed facts, the
/// version tag supplies only its validated prefix. This is for display, not admission.
pub fn build_revision(tag: &str) -> Option<String> {
    build_revision_in(&super::versions_dir(), tag)
}

fn build_revision_in(versions: &std::path::Path, tag: &str) -> Option<String> {
    let channel = Channel::of(tag)?;
    let parsed = parse_build(channel, tag)?;
    let prefix = parsed.commit;
    Some(if full_commit(prefix) {
        prefix.to_owned()
    } else {
        std::fs::read(versions.join(tag).join(RELEASE_FILE))
            .ok()
            .and_then(|bytes| SignedIdentity::decode(tag, &bytes))
            .map_or_else(|| prefix.to_owned(), |facts| facts.commit)
    })
}

/// The signed build name covers the UTC build day, not a mutable GitHub publication time.
struct SignedIdentity {
    commit: String,
    day: NaiveDate,
    line: GameLine,
}

impl SignedIdentity {
    fn read(release: &Release) -> Option<Self> {
        let source = release.nightly.as_deref()?;
        if requires_release_file(source, &release.tag)
            && !release.target_commitish.as_deref().is_some_and(full_commit)
        {
            return None;
        }
        let bytes = super::fetch_small(&crate::signed::asset_url(source, RELEASE_FILE)).ok()??;
        let digest = crate::signed::build_digest(
            source,
            &release.tag,
            RELEASE_FILE,
            &sunrise_launcher_release_verify::trusted_keys_for(super::GAME_REPO),
            super::fetch_small,
        )
        .ok()?;
        if sunrise_launcher_release_verify::sha256_hex(&bytes) != digest {
            return None;
        }
        Self::decode_for(
            source,
            &release.tag,
            &bytes,
            release.target_commitish.as_deref(),
        )
    }

    fn decode_for(
        source: &str,
        tag: &str,
        verified: &[u8],
        expected_commit: Option<&str>,
    ) -> Option<Self> {
        let channel = Channel::of(tag)?;
        let parsed = parse_build(channel, tag)?;
        let facts = verify_release_facts(source, tag, verified, expected_commit).ok()?;
        Some(Self {
            commit: facts.commit,
            day: NaiveDate::parse_from_str(parsed.date, "%Y-%m-%d").ok()?,
            line: GameLine::parse(&facts.version_id)?,
        })
    }

    fn decode(tag: &str, verified: &[u8]) -> Option<Self> {
        let channel = Channel::of(tag)?;
        let parsed = parse_build(channel, tag)?;
        let source = match channel {
            Channel::Nightly => channel_tag_for(channel, parsed.game),
            Channel::Dev => tag.to_owned(),
        };
        Self::decode_for(&source, tag, verified, None)
    }

    fn compare(&self, other: &Self) -> Option<Ordering> {
        if self.commit == other.commit {
            return Some(Ordering::Equal);
        }
        if self.line != other.line {
            return None;
        }
        let order = self.day.cmp(&other.day);
        // The signed release contract has no sequence within a UTC day.
        (order != Ordering::Equal).then_some(order)
    }
}

pub(super) fn full_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

enum TargetOrder {
    Channel(SignedIdentity),
    Stable {
        tag: String,
        commit: String,
        line: GameLine,
    },
    Unknown,
}

fn read_installed_stable(versions_dir: &std::path::Path, tag: &str) -> Option<(String, GameLine)> {
    if !super::is_game_tag(tag) || !versions_dir.join(tag).join(super::COMPLETE).is_file() {
        return None;
    }
    let bytes = std::fs::read(versions_dir.join(tag).join(RELEASE_FILE)).ok()?;
    let facts = verify_release_facts(tag, tag, &bytes, None).ok()?;
    let line = GameLine::parse(&facts.version_id)?;
    Some((facts.commit, line))
}

fn compare_installed_stable(
    versions_dir: &std::path::Path,
    target_tag: &str,
    target_line: &GameLine,
    saved_commit: &str,
) -> Option<Ordering> {
    let mut found: Option<Ordering> = None;
    for entry in std::fs::read_dir(versions_dir).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((commit, line)) = read_installed_stable(versions_dir, &name) else {
            continue;
        };
        if line != *target_line || !commit.eq_ignore_ascii_case(saved_commit) {
            continue;
        }
        let order = super::compare_game_versions(&name, target_tag);
        if let Some(prev) = found {
            if prev != order {
                return None;
            }
        } else {
            found = Some(order);
        }
    }
    found
}

pub(crate) struct WorldBuildOrder {
    target: TargetOrder,
    versions_dir: std::path::PathBuf,
    releases: Vec<Release>,
    comparisons: BTreeMap<String, Option<Ordering>>,
}

impl WorldBuildOrder {
    pub(crate) fn for_target(tag: &str) -> Self {
        let versions_dir = super::versions_dir();
        if super::is_game_tag(tag) {
            return Self::for_stable_in(versions_dir, tag);
        }
        let mut releases = super::release_list()
            .map(|list| world_order_releases(&list))
            .unwrap_or_default();
        if !releases.iter().any(|r| r.tag == tag) {
            releases.extend(dev(tag).unwrap_or_default());
        }
        let target = releases
            .iter()
            .filter(|r| r.tag == tag)
            .find_map(SignedIdentity::read)
            .map_or(TargetOrder::Unknown, TargetOrder::Channel);
        Self {
            target,
            versions_dir,
            releases,
            comparisons: BTreeMap::new(),
        }
    }

    fn for_stable_in(versions_dir: std::path::PathBuf, tag: &str) -> Self {
        let target = match read_installed_stable(&versions_dir, tag) {
            Some((commit, line)) => TargetOrder::Stable {
                tag: tag.to_owned(),
                commit,
                line,
            },
            None => TargetOrder::Unknown,
        };
        Self {
            target,
            versions_dir,
            releases: Vec::new(),
            comparisons: BTreeMap::new(),
        }
    }

    /// Abbreviated tags are only lookup hints, never the saved world's identity.
    pub(crate) fn compare_saved(&mut self, commit: &str) -> Option<Ordering> {
        self.compare_saved_with(commit, SignedIdentity::read)
    }

    fn compare_saved_with(
        &mut self,
        commit: &str,
        read_signed: impl FnMut(&Release) -> Option<SignedIdentity>,
    ) -> Option<Ordering> {
        let normalized = commit.to_ascii_lowercase();
        match &self.target {
            TargetOrder::Unknown => None,
            TargetOrder::Stable {
                tag,
                commit: target_commit,
                line,
            } => {
                if commit.eq_ignore_ascii_case(target_commit) {
                    return Some(Ordering::Equal);
                }
                if !full_commit(&normalized) {
                    return None;
                }
                let versions_dir = self.versions_dir.clone();
                let target_tag = tag.clone();
                let target_line = line.clone();
                *self
                    .comparisons
                    .entry(normalized.clone())
                    .or_insert_with(|| {
                        compare_installed_stable(
                            &versions_dir,
                            &target_tag,
                            &target_line,
                            &normalized,
                        )
                    })
            }
            TargetOrder::Channel(target) => {
                if commit.eq_ignore_ascii_case(&target.commit) {
                    return Some(Ordering::Equal);
                }
                if !full_commit(&normalized) {
                    return None;
                }
                *self
                    .comparisons
                    .entry(normalized.clone())
                    .or_insert_with(|| {
                        let mut signed = self
                            .releases
                            .iter()
                            .filter(|r| {
                                r.nightly.is_some()
                                    && Channel::of(&r.tag)
                                        .and_then(|c| parse_build(c, &r.tag))
                                        .is_some_and(|b| normalized.starts_with(b.commit))
                            })
                            .filter_map(read_signed)
                            .filter(|identity| identity.commit == normalized);
                        let saved = signed.next()?;
                        if signed.any(|identity| {
                            identity.day != saved.day || identity.line != saved.line
                        }) {
                            return None;
                        }
                        saved.compare(target)
                    })
            }
        }
    }
}

fn world_order_releases(list: &[serde_json::Value]) -> Vec<Release> {
    let mut releases = super::exact_game_releases_with(list, &[]);
    // Use each Dev source once for provenance, independent of the picker and update filters.
    releases.retain(|r| Channel::of(&r.tag) != Some(Channel::Dev));
    releases.extend(
        super::parse_releases(list, &[], |tag| is_build(Channel::Dev, tag))
            .into_iter()
            .map(|mut dev| {
                dev.nightly = Some(dev.tag.clone());
                dev
            }),
    );
    releases
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::game_releases_with;

    #[test]
    fn build_revision_prefers_saved_full_facts_to_the_validated_tag_prefix() {
        let versions = tempfile::tempdir().unwrap();
        for (tag, channel, prefix, version_id) in [
            ("nightly-2026-11-20-9425651", "nightly", "9425651", "26.3"),
            (
                "nightly-26.4-2026-12-20-1a2b3c4",
                "nightly",
                "1a2b3c4",
                "26.4",
            ),
            ("dev-26.4.1-2026-12-20-2b3c4d5", "dev", "2b3c4d5", "26.4.1"),
        ] {
            let commit = format!("{prefix}{}", "a".repeat(33));
            assert_eq!(
                build_revision_in(versions.path(), tag).as_deref(),
                Some(prefix)
            );
            let dir = versions.path().join(tag);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(
                dir.join(RELEASE_FILE),
                serde_json::json!({
                    "contract": 1,
                    "launcher_min": "1.0.0",
                    "channel": channel,
                    "build": tag,
                    "commit": commit,
                    "version_id": version_id
                })
                .to_string(),
            )
            .unwrap();
            assert_eq!(build_revision_in(versions.path(), tag), Some(commit));
        }
        assert!(build_revision_in(versions.path(), "nightly-2026-11-20-942565").is_none());
        assert!(build_revision_in(versions.path(), "nightly-2026-11-20").is_none());
        assert!(build_revision_in(versions.path(), "nightly-026.4-2026-12-20-1a2b3c4").is_none());
    }

    #[test]
    fn a_world_saved_by_dev_gets_signed_order_against_a_nightly_target() {
        let saved = "b".repeat(40);
        let tag = "dev-2026-11-19-bbbbbbb";
        let releases = world_order_releases(&[serde_json::json!({
            "tag_name": tag,
            "name": "Dev 2026-11-19 · bbbbbbb",
            "published_at": "2026-11-19T00:00:00Z",
            "prerelease": true,
            "assets": []
        })]);
        assert_eq!(releases.len(), 1);
        let mut order = WorldBuildOrder {
            target: TargetOrder::Channel(SignedIdentity {
                commit: "a".repeat(40),
                day: NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(),
                line: GameLine::legacy(),
            }),
            versions_dir: std::path::PathBuf::new(),
            releases,
            comparisons: BTreeMap::new(),
        };
        assert_eq!(
            order.compare_saved_with(&saved, |release| {
                assert_eq!(release.nightly.as_deref(), Some(tag));
                let signed = serde_json::json!({
                    "contract": 1,
                    "launcher_min": "1.0.0",
                    "channel": "dev",
                    "build": tag,
                    "commit": saved,
                    "version_id": "26.3"
                });
                SignedIdentity::decode(&release.tag, signed.to_string().as_bytes())
            }),
            Some(Ordering::Greater)
        );
    }

    #[test]
    fn world_order_uses_full_signed_identity_and_has_no_order_within_one_day() {
        let decode =
            |build: &str, channel: &str, commit: &str, version_id: Option<&str>, min: &str| {
                let mut value = serde_json::json!({
                    "contract": 1,
                    "launcher_min": min,
                    "channel": channel,
                    "build": build,
                    "commit": commit,
                });
                if let Some(version_id) = version_id {
                    value["version_id"] = serde_json::json!(version_id);
                }
                SignedIdentity::decode(build, &serde_json::to_vec(&value).unwrap())
            };
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let c = "c".repeat(40);
        let (a, b, c) = (a.as_str(), b.as_str(), c.as_str());
        let first = decode(
            "nightly-2026-11-18-aaaaaaa",
            "nightly",
            a,
            Some("26.3"),
            "1.0.0",
        )
        .unwrap();
        let same_day = decode("dev-2026-11-18-bbbbbbb", "dev", b, Some("26.3"), "1.0.0").unwrap();
        let newer = decode(
            "nightly-2026-11-19-bbbbbbb",
            "nightly",
            b,
            Some("26.3"),
            "1.0.0",
        )
        .unwrap();
        let other_line = decode(
            "nightly-26.4-2026-11-19-ccccccc",
            "nightly",
            c,
            Some("26.4"),
            "1.0.0",
        )
        .unwrap();
        assert_eq!(first.compare(&same_day), None);
        assert_eq!(first.compare(&newer), Some(Ordering::Less));
        assert_eq!(newer.compare(&same_day), Some(Ordering::Equal));
        assert_eq!(first.compare(&other_line), None);
        for (build, ch, rev, ver, min) in [
            (
                "nightly-26.4-2026-11-19-ccccccc",
                "nightly",
                c,
                Some("26.3"),
                "1.0.0",
            ),
            (
                "nightly-26.4-2026-11-19-ccccccc",
                "nightly",
                c,
                None,
                "1.0.0",
            ),
            (
                "nightly-26.4-2026-11-19-ccccccc",
                "dev",
                c,
                Some("26.4"),
                "1.0.0",
            ),
            (
                "nightly-26.4-2026-11-19-ccccccc",
                "nightly",
                c,
                Some("26.4"),
                "99.0.0",
            ),
            (
                "nightly-2026-11-18-aaaaaaa",
                "nightly",
                "aaaaaaa",
                Some("26.3"),
                "1.0.0",
            ),
            (
                "nightly-2026-11-18-aaaaaaa",
                "nightly",
                b,
                Some("26.3"),
                "1.0.0",
            ),
            (
                "preview-2026-11-18-bbbbbbb",
                "nightly",
                b,
                Some("26.3"),
                "1.0.0",
            ),
        ] {
            assert!(decode(build, ch, rev, ver, min).is_none(), "{build}");
        }
    }

    #[test]
    fn world_order_resolves_dated_only_nightly_source_and_rejects_mismatched_dated_rows() {
        let commit_264 = "1a2b3c4000000000000000000000000000000002";
        let target_commit = "2b3c4d5000000000000000000000000000000003";
        let dated_tag = "nightly-26.4-2026-12-20";
        let build_id = "nightly-26.4-2026-12-20-1a2b3c4";
        let list = [
            serde_json::json!({
                "tag_name": dated_tag,
                "name": "Nightly 26.4 2026-12-20 · 1a2b3c4",
                "prerelease": true,
                "target_commitish": commit_264,
                "assets": []
            }),
            serde_json::json!({
                "tag_name": "nightly-26.4-2026-12-19",
                "name": "Nightly 26.4 2026-12-20 · 1a2b3c4",
                "prerelease": true,
                "target_commitish": commit_264,
                "assets": []
            }),
            serde_json::json!({
                "tag_name": "nightly-26.4-2026-12-18",
                "name": "Nightly 26.3 2026-12-18 · 1a2b3c4",
                "prerelease": true,
                "target_commitish": commit_264,
                "assets": []
            }),
        ];
        assert!(game_releases_with(&list, &[]).is_empty());
        let releases = world_order_releases(&list);
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].tag, build_id);
        assert_eq!(releases[0].nightly.as_deref(), Some(dated_tag));
        let mut order = WorldBuildOrder {
            target: TargetOrder::Channel(SignedIdentity {
                commit: target_commit.into(),
                day: NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
                line: GameLine::parse("26.4").unwrap(),
            }),
            versions_dir: std::path::PathBuf::new(),
            releases,
            comparisons: BTreeMap::new(),
        };
        assert_eq!(
            order.compare_saved_with(commit_264, |release| {
                let source = release.nightly.as_deref().unwrap();
                let signed = serde_json::json!({
                    "contract": 1,
                    "launcher_min": "1.0.0",
                    "channel": "nightly",
                    "build": build_id,
                    "commit": commit_264,
                    "version_id": "26.4",
                    "branch": "nightly/26.4"
                });
                SignedIdentity::decode_for(
                    source,
                    &release.tag,
                    signed.to_string().as_bytes(),
                    release.target_commitish.as_deref(),
                )
            }),
            Some(Ordering::Less)
        );
    }

    #[test]
    fn verify_release_facts_enforces_s3_contract() {
        let c263 = "0c02067000000000000000000000000000000001";
        let c264 = "1a2b3c4000000000000000000000000000000002";
        let c2641 = "2b3c4d5000000000000000000000000000000003";
        let n264 = "nightly-26.4-2026-12-20-1a2b3c4";
        let dev2641 = "dev-26.4.1-2026-12-20-2b3c4d5";
        for (source, tag, channel, mc, commit, branch) in [
            (
                "26.3-0.1.0",
                "26.3-0.1.0",
                "stable",
                "26.3",
                c263,
                Some("release/26.3"),
            ),
            (
                "26.4-0.1.0",
                "26.4-0.1.0",
                "stable",
                "26.4",
                c264,
                Some("release/26.4"),
            ),
            (
                "26.4.1-0.1.0",
                "26.4.1-0.1.0",
                "stable",
                "26.4.1",
                c2641,
                None,
            ),
            (
                "nightly",
                "nightly-2026-12-20-0c02067",
                "nightly",
                "26.3",
                c263,
                Some("main"),
            ),
            (
                "nightly-26.4",
                n264,
                "nightly",
                "26.4",
                c264,
                Some("nightly/26.4"),
            ),
            (
                "nightly-26.4-2026-12-20",
                n264,
                "nightly",
                "26.4",
                c264,
                Some("nightly/26.4"),
            ),
            (dev2641, dev2641, "dev", "26.4.1", c2641, Some("dev/26.4.1")),
        ] {
            let mut doc = serde_json::json!({
                "contract": 1, "launcher_min": "1.0.0", "channel": channel, "build": tag,
                "commit": commit, "version_id": mc, "future_unknown_field": true
            });
            if let Some(branch) = branch {
                doc["branch"] = serde_json::json!(branch);
            }
            let bytes = serde_json::to_vec(&doc).unwrap();
            let verified = verify_release_facts(source, tag, &bytes, Some(commit)).unwrap();
            assert_eq!(
                (
                    verified.build.as_str(),
                    verified.commit.as_str(),
                    verified.version_id.as_str()
                ),
                (tag, commit, mc)
            );
        }
        let valid_264 = serde_json::json!({
            "contract": 1, "launcher_min": "1.0.0", "channel": "nightly",
            "build": n264, "commit": c264, "version_id": "26.4", "branch": "nightly/26.4"
        });
        let bytes = serde_json::to_vec(&valid_264).unwrap();
        for (src, exp) in [
            ("nightly-26.4", Some(c263)),
            ("nightly-26.3", None),
            ("nightly-26.4-2026-12-19", None),
        ] {
            assert!(verify_release_facts(src, n264, &bytes, exp).is_err());
        }
        for (field, bad) in [
            ("contract", serde_json::json!(2)),
            ("launcher_min", serde_json::json!("99.0.0")),
            ("launcher_min", serde_json::json!("not-semver")),
            ("launcher_min", serde_json::Value::Null),
            ("channel", serde_json::json!("dev")),
            (
                "build",
                serde_json::json!("nightly-26.4-2026-12-19-1a2b3c4"),
            ),
            ("commit", serde_json::json!(c263)),
            ("version_id", serde_json::json!("26.3")),
            ("version_id", serde_json::json!("026.4")),
            ("branch", serde_json::json!("nightly/26.3")),
            ("branch", serde_json::json!("release/26.4")),
            ("branch", serde_json::json!("")),
        ] {
            let mut mutated = valid_264.clone();
            mutated[field] = bad;
            assert!(
                verify_release_facts(
                    "nightly-26.4",
                    n264,
                    &serde_json::to_vec(&mutated).unwrap(),
                    None
                )
                .is_err(),
                "mutated {field}"
            );
        }
        let mut missing_min = valid_264;
        missing_min.as_object_mut().unwrap().remove("launcher_min");
        assert!(verify_release_facts(
            "nightly-26.4",
            n264,
            &serde_json::to_vec(&missing_min).unwrap(),
            None
        )
        .is_err());
    }

    fn published(channel: &str) -> Vec<Release> {
        game_releases_with(
            &[serde_json::json!({
                "tag_name": channel,
                "name": "Nightly 2026-11-10 · 9f13812",
                "published_at": "2026-11-10T17:07:46Z",
                "prerelease": true,
                "assets": [{"name": "sunrise-linux-x86_64.tar.gz", "size": 123}]
            })],
            &[Some("sunrise-linux-x86_64.tar.gz")],
        )
    }

    #[test]
    fn channel_and_exact_version_select_the_same_published_build() {
        let channel = "nightly";
        let releases = published(channel);
        for requested in [channel, "nightly-2026-11-10-9f13812"] {
            let release = by_tag(&releases, requested).unwrap();
            assert_eq!(release.tag, "nightly-2026-11-10-9f13812");
            assert_eq!(release.nightly.as_deref(), Some(channel));
            assert_eq!(
                    release.asset,
                    Some((format!("https://github.com/sunrise-org/sunrise/releases/download/{channel}/sunrise-linux-x86_64.tar.gz"), 123))
                );
        }
    }

    #[test]
    fn a_dev_build_is_found_by_its_tag_and_installs_as_it() {
        const DEV: &str = "dev-2026-11-13-bbbbbbb";
        let (arm, x64) = ("sunrise-windows-arm64.zip", "sunrise-windows-x64.zip");
        let list = [serde_json::json!({
            "tag_name": DEV,
            "name": "Dev 2026-11-13 · bbbbbbb",
            "published_at": "2026-11-13T10:00:00Z",
            "prerelease": true,
            "assets": [{"name": x64, "size": 1}]
        })];
        let found = dev_in(&list, DEV, &[Some(arm), Some(x64)]).unwrap();
        assert_eq!(found.tag, DEV);
        assert_eq!(found.nightly.as_deref(), Some(DEV));
        assert!(found.prerelease);
        assert!(found.asset.unwrap().0.ends_with(&format!("/{DEV}/{x64}")));
        assert_eq!(
            crate::signed::title_version(DEV, &found.name).as_deref(),
            Some(DEV),
            "what install() checks before verifying"
        );
        assert!(dev_in(&list, "dev-2026-11-12-aaaaaaa", &[Some(x64)]).is_none());
        let mut full_release = list;
        full_release[0]["prerelease"] = serde_json::Value::Bool(false);
        assert!(dev_in(&full_release, DEV, &[Some(x64)]).is_none());
        let nightly = [
            serde_json::json!({"tag_name": "nightly", "name": "Nightly 2026-11-13 · bbbbbbb",
                                           "assets": [{"name": x64, "size": 1}]}),
        ];
        assert!(dev_in(&nightly, "nightly", &[Some(x64)]).is_none());
        // Other tags are not looked up here; only a full Dev tag may go to GitHub.
        for tag in ["nightly", "26.3-0.1.0", "preview-2026-11-13-bbbbbbb"] {
            assert!(dev(tag).unwrap().is_none(), "{tag}");
        }
        for tag in ["dev", "dev-2026-11-13", "dev-../../x"] {
            assert!(dev(tag).is_err(), "{tag}");
        }
    }

    #[test]
    fn an_unknown_tag_never_falls_back_to_an_available_build() {
        assert!(published("nightly-2026-11-10").is_empty());
        let releases = published("nightly");
        assert!(by_tag(&releases, "nightly-2026-11-09").is_none());
        assert!(by_tag(&releases, "nightly-2026-11-10-deadbee").is_none());
        assert!(by_tag(&[], "nightly").is_none());
    }

    #[test]
    fn exact_commit_recovers_from_dated_nightly_after_rolling_rotates() {
        const COMMIT_OLD: &str = "1a2b3c4000000000000000000000000000000002";
        const COMMIT_NEW: &str = "abcdef0000000000000000000000000000000003";
        let list = [
            serde_json::json!({
                "tag_name": "nightly-26.4",
                "name": "Nightly 26.4 2026-12-21 · abcdef0",
                "target_commitish": COMMIT_NEW,
                "prerelease": true,
                "assets": []
            }),
            serde_json::json!({
                "tag_name": "nightly-26.4-2026-12-20",
                "name": "Nightly 26.4 2026-12-20 · 1a2b3c4",
                "target_commitish": COMMIT_OLD,
                "prerelease": true,
                "assets": []
            }),
        ];
        assert_eq!(
            exact_pins_in(&list, "nightly-26.4", "nightly-26.4-2026-12-20-1a2b3c4")
                .and_then(|pins| pins.commit)
                .as_deref(),
            Some(COMMIT_OLD)
        );
        assert_eq!(
            exact_pins_in(&list, "nightly-26.3", "nightly-26.4-2026-12-20-1a2b3c4"),
            None
        );
        assert_eq!(
            exact_pins_in(
                &list,
                "nightly-26.4-2026-12-19",
                "nightly-26.4-2026-12-20-1a2b3c4"
            ),
            None
        );
    }

    #[test]
    fn a_stable_branch_target_names_no_commit_and_other_channels_keep_theirs() {
        const FULL: &str = "1a2b3c4000000000000000000000000000000002";
        for (source, target, bound) in [
            ("26.4-0.1.0", Some("main"), None),
            ("26.4-0.1.0", Some("1a2b3c4"), None),
            ("26.4-0.1.0", None, None),
            ("26.4-0.1.0", Some(FULL), Some(FULL)),
            ("nightly-26.4", Some("main"), Some("main")),
            ("dev-26.4-2026-12-20-1a2b3c4", Some("main"), Some("main")),
            ("nightly-26.4", None, None),
        ] {
            assert_eq!(release_commit(source, target), bound, "{source} {target:?}");
        }
        let nightly = "nightly-26.4-2026-12-20-1a2b3c4";
        for (source, tag, needed) in [
            ("26.4-0.1.0", "26.4-0.1.0", false),
            ("26.4-0.1.1", "26.4-0.1.0", true),
            ("26.4-0.1.0", nightly, true),
            ("nightly-26.4", nightly, true),
            ("nightly-26.4", "26.4-0.1.0", true),
        ] {
            assert_eq!(needs_release_commit(source, tag), needed, "{source} {tag}");
        }
    }

    #[test]
    fn exact_pins_carry_a_stables_checksums_without_its_branch_target() {
        let sums = "a".repeat(64);
        let row = |tag: &str, name: &str, target: &str, prerelease: bool| {
            let release = serde_json::json!({
                "tag_name": tag, "name": name, "target_commitish": target,
                "prerelease": prerelease, "assets": [],
                "indexed": {"sums": sums, "sdk": "absent"}
            });
            [release]
        };
        let stable = "26.4-0.1.0";
        let pins = |target| exact_pins_in(&row(stable, "Sunrise", target, false), stable, stable);
        let full = "1a2b3c4000000000000000000000000000000002";
        for (target, commit) in [("main", None), (full, Some(full.to_owned()))] {
            let sums = Some(sums.clone());
            assert_eq!(pins(target), Some(ReleasePins { commit, sums }));
        }
        // A Nightly whose target isn't its full commit gives no pins, checksums included.
        let nightly = |target| {
            let list = row(
                "nightly-26.4",
                "Nightly 26.4 2026-12-20 · 1a2b3c4",
                target,
                true,
            );
            exact_pins_in(&list, "nightly-26.4", "nightly-26.4-2026-12-20-1a2b3c4")
        };
        assert_eq!(nightly("main"), None);
        assert_eq!(
            nightly(full).and_then(|pins| pins.commit).as_deref(),
            Some(full)
        );
    }

    #[test]
    fn a_dev_build_comes_from_its_draft_or_else_from_the_published_rows_with_their_pins() {
        const DEV: &str = "dev-26.4-2026-12-20-1a2b3c4";
        const FULL: &str = "1a2b3c4000000000000000000000000000000002";
        let sums = "a".repeat(64);
        let row = |indexed: serde_json::Value| {
            serde_json::json!({
                "tag_name": DEV, "name": "Dev 26.4 2026-12-20 · 1a2b3c4", "prerelease": true,
                "target_commitish": FULL, "assets": [], "indexed": indexed
            })
        };
        let listed = row(serde_json::json!({"sums": sums, "sdk": "absent"}));
        let published = |tag: &str| {
            assert_eq!(tag, DEV);
            Ok::<_, String>(vec![listed.clone()])
        };
        let rows = dev_rows(DEV, |_| Ok::<_, String>(None), published).unwrap();
        let dev = dev_in(&rows, DEV, &[]).unwrap();
        let pins = ReleasePins::of(&dev);
        assert_eq!(pins.commit.as_deref(), Some(FULL));
        assert_eq!(pins.sums, Some(sums));

        let unasked =
            |_: &str| -> Result<Vec<serde_json::Value>, String> { panic!("a draft needs no list") };
        let draft = row(serde_json::Value::Null);
        let rows = dev_rows(DEV, |_| Ok::<_, String>(Some(draft)), unasked).unwrap();
        let dev = dev_in(&rows, DEV, &[]).unwrap();
        assert_eq!(ReleasePins::of(&dev).sums, None);
        let refused = dev_rows(DEV, |_| Err("no such draft".to_owned()), unasked);
        assert_eq!(refused, Err(LookupError("no such draft".into())));
    }

    #[test]
    fn a_failed_or_empty_pin_lookup_is_logged() {
        let rows = |_: &str| Ok::<_, String>(Vec::new());
        let offline = || Err::<Vec<serde_json::Value>, _>("no route to the list".to_owned());
        let logged = |source: &str, tag: &str, dev: Result<Option<Release>, String>| {
            let before = crate::launcher_log::since(0).0;
            assert_eq!(exact_pins_with(source, tag, |_| dev, offline, rows), None);
            let (_, lines) = crate::launcher_log::since(before);
            let mine = lines.into_iter().filter(|line| line.contains(tag));
            mine.collect::<Vec<_>>().join("\n")
        };
        let stable = logged("26.4-0.77.1", "26.4-0.77.1", Ok(None));
        assert!(
            stable.contains("couldn't look up its published release"),
            "{stable}"
        );
        assert!(stable.contains("no release published under"), "{stable}");
        let dev = "dev-26.4-2026-12-20-77aa77a";
        let dev = logged(dev, dev, Err("no such Dev build".into()));
        assert!(
            dev.contains("couldn't look up its published release"),
            "{dev}"
        );
    }

    #[test]
    fn a_build_is_found_by_its_exact_tag_with_this_platforms_file() {
        let Some(asset) = super::super::ASSET else {
            return;
        };
        const OLD: &str = "nightly-26.4-2026-12-02-1a2b3c4";
        let row = |tag: &str, name: &str, prerelease: bool, asset: &str| {
            serde_json::json!({
                "tag_name": tag, "name": name, "prerelease": prerelease,
                "target_commitish": "1a2b3c4000000000000000000000000000000002",
                "assets": [{"name": asset, "size": 7}]
            })
        };
        let rows = [
            row("26.4-0.1.0", "Sunrise 26.4-0.1.0", false, asset),
            row(
                "26.4-0.1.1",
                "Sunrise 26.4-0.1.1",
                false,
                "another-platform.zip",
            ),
            row(
                "nightly-26.4-2026-12-02",
                "Nightly 26.4 2026-12-02 · 1a2b3c4",
                true,
                asset,
            ),
        ];
        let find = |tag| {
            let base = crate::native_mods::sdk_cache::Base::Folder("/nowhere".into());
            exact_release_in(&rows, tag, &super::super::Settings::default(), &base, &[])
        };
        let stable = find("26.4-0.1.0").unwrap().unwrap();
        assert_eq!(
            (stable.tag.as_str(), stable.asset.unwrap().1),
            ("26.4-0.1.0", 7)
        );
        let nightly = find(OLD).unwrap().unwrap();
        assert_eq!(nightly.tag, OLD);
        assert_eq!(nightly.nightly.as_deref(), Some("nightly-26.4-2026-12-02"));
        assert!(find("26.4-0.1.1").is_err());
        assert_eq!(find("26.4-0.1.2").unwrap().map(|release| release.tag), None);
    }

    #[test]
    fn stable_world_order_matches_authenticated_commit_and_same_line_versions() {
        let versions = tempfile::tempdir().unwrap();
        let write_facts =
            |tag: &str, commit: &str, version_id: &str, channel: &str, complete: bool| {
                let dir = versions.path().join(tag);
                std::fs::create_dir_all(&dir).unwrap();
                if complete {
                    std::fs::write(dir.join(super::super::COMPLETE), []).unwrap();
                }
                std::fs::write(
                    dir.join(RELEASE_FILE),
                    serde_json::json!({
                        "contract": 1,
                        "launcher_min": "1.0.0",
                        "channel": channel,
                        "build": tag,
                        "commit": commit,
                        "version_id": version_id
                    })
                    .to_string(),
                )
                .unwrap();
            };
        let c1 = "1".repeat(40);
        let c2 = "2".repeat(40);
        let c3 = "3".repeat(40);
        let c5 = "5".repeat(40);
        let c264 = "4".repeat(40);
        let unknown = "9".repeat(40);
        write_facts("26.3-0.1.0", &c1, "26.3", "stable", true);
        write_facts("26.3-0.2.0", &c2, "26.3", "stable", true);
        write_facts("26.3-0.3.0", &c3, "26.3", "stable", true);
        write_facts("26.3-0.5.0", &c5, "26.3", "stable", false);
        write_facts("26.4-0.1.0", &c264, "26.4", "stable", true);

        let mut order = WorldBuildOrder::for_stable_in(versions.path().to_owned(), "26.3-0.2.0");
        assert_eq!(order.compare_saved(&c2), Some(Ordering::Equal));
        assert_eq!(
            order.compare_saved(&c2.to_uppercase()),
            Some(Ordering::Equal)
        );
        assert_eq!(order.compare_saved(&c1), Some(Ordering::Less));
        assert_eq!(order.compare_saved(&c3), Some(Ordering::Greater));
        assert_eq!(order.compare_saved(&c5), None);
        assert_eq!(order.compare_saved(&c264), None);
        assert_eq!(order.compare_saved(&unknown), None);

        // Tampered or invalid Stable release facts fail closed to Unknown.
        write_facts("26.3-0.4.0", &c3, "26.3", "nightly", true);
        let mut tampered = WorldBuildOrder::for_stable_in(versions.path().to_owned(), "26.3-0.4.0");
        assert_eq!(tampered.compare_saved(&c3), None);

        // Incomplete target Stable directory also fails closed to Unknown.
        let mut incomplete =
            WorldBuildOrder::for_stable_in(versions.path().to_owned(), "26.3-0.5.0");
        assert_eq!(incomplete.compare_saved(&c5), None);
    }
}
