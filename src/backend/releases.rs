//! Releases: their order, parsing the game's and the launcher's, the SDK offers, and the update check.
use super::{
    asset_installed, compare_game_versions, dev_date, fetch_small, game_assets_for, installation,
    installed, is_game_tag, launcher_asset, native_windows_architecture,
    selected_game_architecture, LauncherCheckError, Release, Settings, ASSET, GAME_FALLBACK,
    GAME_REPO, LAUNCHER_TAG_PREFIX,
};
use sunrise_launcher_domain::{IndexedBuild, IndexedSdk};

mod feeds;
pub(crate) use feeds::release_rows_for;
pub(super) use feeds::{find_build, release_list, release_row, release_rows_for_build, with_notes};

/// The launcher version in a `vX.Y.Z` tag of [`LAUNCHER_REPO`](super::LAUNCHER_REPO), or None for any other tag: the verifier's own grammar, so discovery never takes a tag it would refuse.
pub fn launcher_version(tag: &str) -> Option<&str> {
    sunrise_launcher_release_verify::launcher_version(tag)
}

/// The tag this launcher was released as: release.yml gives it (`SUNRISE_LAUNCHER_TAG`); any other build is `v` and its version.
pub fn own_tag() -> String {
    own_tag_of(
        option_env!("SUNRISE_LAUNCHER_TAG"),
        option_env!("SUNRISE_LAUNCHER_VERSION"),
    )
}

pub(super) fn own_tag_of(tag: Option<&str>, injected: Option<&str>) -> String {
    match (
        tag.filter(|t| !t.is_empty()),
        injected.filter(|v| !v.is_empty()),
    ) {
        (Some(tag), _) => tag.to_string(),
        (None, Some(version)) => format!("{LAUNCHER_TAG_PREFIX}{version}"),
        (None, None) => format!("{LAUNCHER_TAG_PREFIX}{}", env!("CARGO_PKG_VERSION")),
    }
}

/// Launcher version ordering, including historical launcher tags: the tags from
/// before 0.2 (`vYYYY.MM.DD[.N]`, `launcher-vX.Y.Z`) and bare versions first, compared number by
/// number with missing parts as zero and anything after a `-` ignored, as launchers always did;
/// then the 0.2 tags (`vX.Y.Z`, `launcher@X.Y.Z`) in semver's order, a pre-release
/// (`v0.3.0-rc.1`) before its release.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReleaseOrder {
    /// Numbers without trailing zeros, so 1.2 and 1.2.0 are equal.
    Before02(Vec<u64>),
    Semver([u64; 4], Prerelease),
}

/// (is a release, the pre-release's identifiers): a release follows every pre-release of its
/// version; identifiers compare one by one, numbers before words, a shorter list first.
pub type Prerelease = (bool, Vec<Identifier>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Identifier {
    Number(u64),
    Word(String),
}

/// Semver's majors stay below this; a date tag's first number is a year.
const FIRST_YEAR: u64 = 1000;

pub fn release_order(tag: &str) -> ReleaseOrder {
    // The game repository's launcher tags (`launcher@X.Y.Z`, before that `launcher-vX.Y.Z`) still order among the rest.
    let semver = tag
        .strip_prefix("launcher@")
        .or_else(|| tag.strip_prefix(LAUNCHER_TAG_PREFIX))
        .and_then(semver_order);
    semver.unwrap_or_else(|| {
        let v = tag
            .strip_prefix("launcher-v")
            .or_else(|| tag.strip_prefix("launcher@"))
            .unwrap_or(tag);
        let v = v.strip_prefix('v').unwrap_or(v);
        let mut parts: Vec<u64> = v
            .split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect();
        while parts.last() == Some(&0) {
            parts.pop();
        }
        ReleaseOrder::Before02(parts)
    })
}

/// `MAJOR.MINOR.PATCH[.BUILD][-PRE]` with a major below [`FIRST_YEAR`], or None.
fn semver_order(version: &str) -> Option<ReleaseOrder> {
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let numbers: Vec<u64> = core
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let [major, minor, patch, build] = match numbers.as_slice() {
        &[major, minor, patch] => [major, minor, patch, 0],
        &[major, minor, patch, build] => [major, minor, patch, build],
        _ => return None,
    };
    if major >= FIRST_YEAR {
        return None;
    }
    let pre = match pre {
        None => (true, Vec::new()),
        Some(pre) => (
            false,
            pre.split('.')
                .map(|id| {
                    (!id.is_empty()).then(|| {
                        id.parse()
                            .map_or_else(|_| Identifier::Word(id.to_string()), Identifier::Number)
                    })
                })
                .collect::<Option<_>>()?,
        ),
    };
    Some(ReleaseOrder::Semver([major, minor, patch, build], pre))
}

/// Compares two tags or versions by [`release_order`].
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    release_order(a).cmp(&release_order(b))
}

/// The game's releases in `list` whose tag passes `keep`, with assets in preference order.
pub(super) fn parse_releases(
    list: &[serde_json::Value],
    assets: &[Option<&str>],
    keep: fn(&str) -> bool,
) -> Vec<Release> {
    let mut out: Vec<_> = parse_releases_from(list, assets, keep, crate::signed::asset_url)
        .into_iter()
        .map(|release| {
            // More than one Dev build can be published on a build day. The abbreviated
            // commit disambiguates them, but does not order them. Parse once so mixed UTC
            // offsets compare by instant and invalid timestamps stay consistently last
            // within the build day.
            let published = dev_date(&release.tag).and_then(|_| {
                chrono::DateTime::parse_from_rfc3339(&release.published_at)
                    .ok()
                    .map(chrono::DateTime::<chrono::Utc>::from)
            });
            (release, published)
        })
        .collect();
    out.sort_by(|(a, a_published), (b, b_published)| {
        compare_game_versions(&b.tag, &a.tag).then_with(|| b_published.cmp(a_published))
    });
    out.into_iter().map(|(release, _)| release).collect()
}

/// This launcher's releases in `list` (from [`LAUNCHER_REPO`](super::LAUNCHER_REPO)), newest first, with the asset named `asset`, downloaded from there.
pub(crate) fn parse_launcher_releases(
    list: &[serde_json::Value],
    asset: Option<&str>,
) -> Vec<Release> {
    let mut out = parse_releases_from(
        list,
        &[asset],
        is_launcher_tag,
        crate::signed::launcher_asset_url,
    );
    out.sort_by(|a, b| compare_versions(&b.tag, &a.tag));
    out
}

fn parse_releases_from(
    list: &[serde_json::Value],
    assets: &[Option<&str>],
    keep: fn(&str) -> bool,
    url: fn(&str, &str) -> String,
) -> Vec<Release> {
    let mut out = Vec::new();
    for r in list {
        let tag = r["tag_name"].as_str().unwrap_or_default();
        if r["draft"].as_bool().unwrap_or(false) || !keep(tag) {
            continue;
        }
        let found = assets.iter().flatten().find_map(|name| {
            r["assets"].as_array()?.iter().find_map(|asset| {
                (asset["name"].as_str()? == *name)
                    .then(|| Some((url(tag, name), asset["size"].as_u64()?)))?
            })
        });
        let published = r["published_at"].as_str().unwrap_or_default();
        out.push(Release {
            tag: tag.into(),
            name: r["name"].as_str().unwrap_or_default().into(),
            body: notes_of(r),
            date: published.chars().take(10).collect(),
            time: published.get(11..16).unwrap_or_default().into(),
            published_at: published.into(),
            asset: found,
            prerelease: r["prerelease"].as_bool().unwrap_or(false),
            nightly: None,
            target_commitish: r["target_commitish"].as_str().map(str::to_owned),
            indexed: indexed_build(tag, &r["indexed"]),
        });
    }
    out
}

/// The signed index's part of a row; GitHub's own rows have none.
fn indexed_build(tag: &str, value: &serde_json::Value) -> Option<IndexedBuild> {
    match serde::Deserialize::deserialize(value) {
        Ok(indexed) => indexed,
        Err(error) => {
            crate::elog!(
                "release-index: fallback=release-check tag={tag} reason=row detail=\"{error}\""
            );
            None
        }
    }
}

/// A GitHub release row's notes.
fn notes_of(row: &serde_json::Value) -> String {
    row["body"]
        .as_str()
        .unwrap_or_default()
        .replace("\r\n", "\n")
}

fn is_launcher_tag(tag: &str) -> bool {
    launcher_version(tag).is_some()
}

/// Published Sunrise builds: the current Nightly, then Dev and Stable builds, newest first
/// within each channel. Dated Nightlies and launcher releases aren't offered here.
pub fn releases() -> Result<Vec<Release>, String> {
    Ok(game_releases(&release_list()?))
}

/// The game's builds in `list`, newest first. A Nightly is listed under the version it installs as
/// ([`crate::nightly::version_of`]); only the current one (`nightly`) is an update.
pub(crate) fn game_releases(list: &[serde_json::Value]) -> Vec<Release> {
    game_releases_from(
        list,
        &Settings::load(),
        &crate::native_mods::sdk_cache::Base::from_env(),
        &sunrise_launcher_release_verify::trusted_keys_for(GAME_REPO),
    )
}

pub(super) fn game_releases_from(
    list: &[serde_json::Value],
    settings: &Settings,
    base: &crate::native_mods::sdk_cache::Base,
    keys: &[sunrise_launcher_release_verify::PublicKey],
) -> Vec<Release> {
    let (mut releases, target) = game_releases_candidates(list, settings);
    if let Some(target) = target {
        check_sdk_offers(&mut releases, target, base, keys);
    }
    releases
}

pub(super) fn game_releases_candidates(
    list: &[serde_json::Value],
    settings: &Settings,
) -> (Vec<Release>, Option<&'static str>) {
    let (mut releases, target) = game_releases_candidates_with(list, settings, game_releases_with);
    for release in &mut releases {
        if needs_newer_launcher(release) {
            release.asset = None;
        }
    }
    (releases, target)
}

/// The build `tag` names in `list` for an explicit install, a dated Nightly included. An SDK-only
/// one that needs a newer launcher keeps its asset here, so [`check_sdk_offer_strict`] can say so.
pub(super) fn explicit_candidate(
    list: &[serde_json::Value],
    tag: &str,
    settings: &Settings,
) -> Option<Release> {
    [game_releases_with, exact_game_releases_with]
        .into_iter()
        .find_map(|parse| {
            let (releases, _) = game_releases_candidates_with(list, settings, parse);
            super::release_selection::by_tag(&releases, tag).cloned()
        })
}

fn game_releases_candidates_with(
    list: &[serde_json::Value],
    settings: &Settings,
    parse: fn(&[serde_json::Value], &[Option<&str>]) -> Vec<Release>,
) -> (Vec<Release>, Option<&'static str>) {
    let assets = game_assets_for(
        std::env::consts::OS,
        native_windows_architecture(),
        std::env::consts::ARCH,
        settings.game_architecture,
    );
    let (asset, fallback) = assets.map_or((ASSET, GAME_FALLBACK), |(asset, fallback)| {
        (Some(asset), fallback)
    });
    let target = installation::sdk_target(selected_game_architecture(settings));
    let mut releases = parse(
        list,
        &[asset, fallback, target.map(|_| sunrise_launcher_sdk::INDEX)],
    );
    if let Some(target) = target {
        for release in &mut releases {
            apply_indexed_offer(release, target);
        }
    }
    (releases, target)
}

fn is_sdk_only(release: &Release) -> bool {
    asset_installed(release, Some(sunrise_launcher_sdk::INDEX), None).is_some()
}

/// Whether only the release's own files can say if its SDK has this platform.
pub(super) fn is_sdk_candidate(release: &Release) -> bool {
    is_sdk_only(release)
        && release
            .indexed
            .as_ref()
            .is_none_or(|indexed| indexed.sdk == IndexedSdk::Unresolved)
}

/// Whether the signed index says this launcher is too old to install the release from its SDK.
fn needs_newer_launcher(release: &Release) -> bool {
    is_sdk_only(release)
        && release
            .indexed
            .as_ref()
            .is_some_and(|indexed| indexed.sdk == IndexedSdk::NeedsNewerLauncher)
}

/// Withdraws an SDK-only offer the signed index says has nothing for `target`, without a request.
fn apply_indexed_offer(release: &mut Release, target: &str) {
    let offered = match release.indexed.as_ref().map(|indexed| &indexed.sdk) {
        Some(IndexedSdk::Absent) => false,
        Some(IndexedSdk::Targets(targets)) => targets.iter().any(|t| t == target),
        Some(IndexedSdk::NeedsNewerLauncher | IndexedSdk::Unresolved) | None => true,
    };
    if !offered && is_sdk_only(release) {
        release.asset = None;
    }
}

/// Strip unverified SDK-only candidates so known static builds can be published immediately.
fn static_only_offers(candidates: &[Release]) -> Vec<Release> {
    candidates
        .iter()
        .cloned()
        .map(|mut release| {
            if is_sdk_candidate(&release) {
                release.asset = None;
            }
            release
        })
        .collect()
}

/// How many SDK-only releases one catalogue read checks, at several requests each.
const MAX_SDK_CHECKS: usize = 4;

/// Verify the SDK-only candidates in `releases` and return whether at least one remained offered.
fn check_sdk_offers(
    releases: &mut [Release],
    target: &str,
    base: &crate::native_mods::sdk_cache::Base,
    keys: &[sunrise_launcher_release_verify::PublicKey],
) -> bool {
    check_sdk_offers_with(releases, |release| {
        crate::native_mods::sdk_cache::offers_game(
            &release.tag,
            release.nightly.as_deref().unwrap_or(&release.tag),
            release.target_commitish.as_deref(),
            target,
            base,
            keys,
        )
    })
}

/// Checks at most [`MAX_SDK_CHECKS`] candidates in parallel; the rest are left unoffered.
fn check_sdk_offers_with(
    releases: &mut [Release],
    offers: impl Fn(&Release) -> bool + Sync,
) -> bool {
    let checked = sdk_check_order(releases);
    let (checked, skipped) = checked.split_at(checked.len().min(MAX_SDK_CHECKS));
    if !skipped.is_empty() {
        crate::elog!(
            "release-sdk: fallback=partial-check checked={} unoffered={}",
            checked.len(),
            skipped.len()
        );
    }
    for index in skipped {
        releases[*index].asset = None;
    }
    std::thread::scope(|scope| {
        for (index, release) in releases.iter_mut().enumerate() {
            if checked.contains(&index) {
                let offers = &offers;
                scope.spawn(move || {
                    if !offers(release) {
                        release.asset = None;
                    }
                });
            }
        }
    });
    checked.iter().any(|index| releases[*index].asset.is_some())
}

/// Indexes of the SDK candidates in `releases` (newest first within a channel): the newest of every
/// game line and channel before any second one, Stable first, so many Nightlies can't hide a Stable.
fn sdk_check_order(releases: &[Release]) -> Vec<usize> {
    use crate::instances::Channel;
    let mut seen = std::collections::HashMap::new();
    let mut order: Vec<_> = releases
        .iter()
        .enumerate()
        .filter(|(_, release)| is_sdk_candidate(release))
        .map(|(index, release)| {
            let channel = match Channel::of_release(release) {
                Some(Channel::Stable) => 0,
                Some(Channel::Nightly) => 1,
                Some(Channel::Dev) => 2,
                None => 3,
            };
            let rank = seen.entry((release.game_line(), channel)).or_insert(0usize);
            *rank += 1;
            (*rank, channel, index)
        })
        .collect();
    order.sort_unstable();
    order.into_iter().map(|(.., index)| index).collect()
}

/// Like [`check_sdk_offers`] for one release, but preserves lookup/verification errors for explicit installs instead
/// of turning them into a missing-build message. A release that needs a newer launcher is asked too: its own files
/// say which.
pub(super) fn check_sdk_offer_strict(
    release: &mut Release,
    target: &str,
    base: &crate::native_mods::sdk_cache::Base,
    keys: &[sunrise_launcher_release_verify::PublicKey],
) -> Result<(), String> {
    apply_indexed_offer(release, target);
    if is_sdk_candidate(release) || needs_newer_launcher(release) {
        match crate::native_mods::sdk_cache::check_game_offer(
            &release.tag,
            release.nightly.as_deref().unwrap_or(&release.tag),
            release.target_commitish.as_deref(),
            target,
            base,
            keys,
        ) {
            Ok(true) => {}
            Ok(false) => release.asset = None,
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

/// Parse game releases for Follow feeds (rolling Nightlies only); SDK candidates are checked after parsing.
pub(super) fn game_releases_with(
    list: &[serde_json::Value],
    assets: &[Option<&str>],
) -> Vec<Release> {
    parse_game_releases(list, assets, false)
}

/// Parse game releases for exact installs and signed provenance, including dated Nightly sources.
pub(crate) fn exact_game_releases_with(
    list: &[serde_json::Value],
    assets: &[Option<&str>],
) -> Vec<Release> {
    parse_game_releases(list, assets, true)
}

fn parse_game_releases(
    list: &[serde_json::Value],
    assets: &[Option<&str>],
    include_dated_nightlies: bool,
) -> Vec<Release> {
    use sunrise_launcher_release_verify::{
        build_title_version, parse_build, parse_nightly_tag, Channel,
    };
    let keep = if include_dated_nightlies {
        is_source_tag
    } else {
        |tag: &str| {
            parse_nightly_tag(tag).is_some_and(|n| n.date.is_none())
                || dev_date(tag).is_some()
                || is_game_tag(tag)
        }
    };
    let mut out = parse_releases(list, assets, keep);
    out.retain_mut(|r| match Channel::of(&r.tag) {
        Some(Channel::Nightly) => admit_nightly_release(r, include_dated_nightlies),
        Some(Channel::Dev) => {
            if !r.prerelease || build_title_version(Channel::Dev, &r.name).as_ref() != Some(&r.tag)
            {
                return false;
            }
            let Some(parsed) = parse_build(Channel::Dev, &r.tag) else {
                return false;
            };
            if let Some(tc) = r.target_commitish.as_deref() {
                if !super::release_selection::full_commit(tc) || !tc.starts_with(parsed.commit) {
                    return false;
                }
            }
            r.nightly = Some(r.tag.clone());
            true
        }
        None => !r.prerelease,
    });
    out
}

/// Whether a game build can be published under `tag`, a dated Nightly included.
fn is_source_tag(tag: &str) -> bool {
    sunrise_launcher_release_verify::parse_nightly_tag(tag).is_some()
        || dev_date(tag).is_some()
        || is_game_tag(tag)
}

fn admit_nightly_release(r: &mut Release, include_dated: bool) -> bool {
    use sunrise_launcher_release_verify::{
        build_title_version, parse_build, parse_nightly_tag, tag_game_line, Channel,
    };
    let Some(tag_parsed) = parse_nightly_tag(&r.tag) else {
        return false;
    };
    if let Some(tag_date) = tag_parsed.date {
        if !include_dated {
            return false;
        }
        let Some(title_ver) = build_title_version(Channel::Nightly, &r.name) else {
            return false;
        };
        let Some(parsed) = parse_build(Channel::Nightly, &title_ver) else {
            return false;
        };
        if parsed.game != tag_parsed.game || parsed.date != tag_date {
            return false;
        }
        if let Some(tc) = r.target_commitish.as_deref() {
            if !super::release_selection::full_commit(tc) || !tc.starts_with(parsed.commit) {
                return false;
            }
        }
        let dated_tag = std::mem::replace(&mut r.tag, title_ver);
        r.prerelease = false;
        r.nightly = Some(dated_tag);
        return true;
    }
    let version = crate::nightly::version_of(r);
    let version_game = parse_build(Channel::Nightly, &version)
        .map(|b| b.game)
        .or_else(|| parse_nightly_tag(&version).map(|n| n.game));
    if tag_game_line(&version) != Some(tag_parsed.game_line())
        || version_game != Some(tag_parsed.game)
    {
        return false;
    }
    if let (Some(tc), Some(build)) = (
        r.target_commitish.as_deref(),
        parse_build(Channel::Nightly, &version),
    ) {
        if !super::release_selection::full_commit(tc) || !tc.starts_with(build.commit) {
            return false;
        }
    }
    let source_tag = std::mem::replace(&mut r.tag, version);
    r.prerelease = false;
    r.nightly = Some(source_tag);
    true
}

/// Check the launcher's own release feed. An explicit check must ask GitHub even if the
/// cache is fresh, and must not report old cached results as a successful check.
pub fn refresh_launcher_update() -> Result<Option<Release>, LauncherCheckError> {
    checked_launcher_update(crate::github::CachePolicy::Revalidate)
}

/// Advertise a newer launcher only when its manifest was signed for this tag and platform.
pub(super) fn checked_launcher_update(
    policy: crate::github::CachePolicy,
) -> Result<Option<Release>, LauncherCheckError> {
    let keys = sunrise_launcher_release_verify::trusted_launcher_keys();
    feeds::online(|feeds| feeds.launcher_offer(policy, launcher_asset(), &keys, fetch_small))
}

/// The newest launcher release in `list`, if newer than this one and its manifest is signed.
/// `current_sums` asks the release index again for a release's `SHA256SUMS`.
pub(super) fn signed_launcher_offer(
    list: &[serde_json::Value],
    asset: &str,
    keys: &[sunrise_launcher_release_verify::PublicKey],
    fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    current_sums: impl FnOnce(&str) -> Option<String>,
) -> Result<Option<Release>, LauncherCheckError> {
    let Some(release) = launcher_update(&parse_launcher_releases(list, Some(asset))) else {
        return Ok(None);
    };
    launcher_offer_digest(&release, asset, keys, fetch, current_sums)?;
    Ok(Some(release))
}

/// The signed SHA-256 of `asset` in the launcher release `release`. One the release index offered
/// must hold the `SHA256SUMS` the index names, now or once asked again; until it does, it is only
/// unavailable: a release can be replaced while it is read.
pub(super) fn launcher_offer_digest<E: Into<String>>(
    release: &Release,
    asset: &str,
    keys: &[sunrise_launcher_release_verify::PublicKey],
    fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, E>,
    current_sums: impl FnOnce(&str) -> Option<String>,
) -> Result<String, LauncherCheckError> {
    let signed = crate::signed::launcher_digest(&release.tag, asset, keys, fetch)?;
    let pinned = release.indexed.as_ref().map(|build| build.sums.as_str());
    installation::check_sums(&release.tag, pinned, &signed.sums, || {
        current_sums(&release.tag)
    })
    .map_err(|error| LauncherCheckError::Unavailable(error.into()))?;
    Ok(signed.asset)
}

/// The newest Sunrise release that has a build for this platform.
pub fn latest(releases: &[Release]) -> Option<&Release> {
    releases.iter().find(|r| r.asset.is_some())
}

/// The newest downloadable Sunrise release on `line` for `channel`, never crossing lines.
pub fn latest_for_line<'a>(
    line: &sunrise_launcher_domain::GameLine,
    channel: crate::instances::Channel,
    releases: &'a [Release],
) -> Option<&'a Release> {
    channel
        .following_for_line(line, releases)
        .builds_for_line(line, releases)
        .next()
}

/// How often a launcher left open looks for new releases: they come out several times a day.
pub const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// What a check found: a newer Sunrise build and a newer launcher, each feed checked on its own, with why one couldn't be read.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Updates {
    pub sunrise: Option<Release>,
    pub launcher: Option<Release>,
    pub sunrise_error: Option<String>,
    pub launcher_error: Option<LauncherCheckError>,
}

/// Update check scoped to one Minecraft game line and channel.
pub fn sunrise_update_for_line<'a>(
    releases: &'a [Release],
    installed: &[String],
    line: &sunrise_launcher_domain::GameLine,
    channel: crate::instances::Channel,
) -> Option<&'a Release> {
    let newest = channel.builds_for_line(line, releases).next()?;
    if installed.contains(&newest.tag) {
        return None;
    }
    let newest_on_line = installed.iter().find(|tag| {
        sunrise_launcher_domain::GameLine::of_tag(tag).as_ref() == Some(line)
            && crate::instances::Channel::of_build(tag) == Some(channel)
            && !crate::draft_releases::is_test_build(tag)
    });
    let newer = newest_on_line.is_none_or(|tag| {
        let order = compare_game_versions(&newest.tag, tag);
        match channel {
            crate::instances::Channel::Stable => order.is_gt(),
            crate::instances::Channel::Nightly | crate::instances::Channel::Dev => order.is_ge(),
        }
    });
    newer.then_some(newest)
}

/// An update stays on the profile's followed channel and installed Minecraft game line.
pub fn sunrise_update<'a>(
    releases: &'a [Release],
    installed: &[String],
    channel: crate::instances::Channel,
) -> Option<&'a Release> {
    let line = crate::instances::newest_installed(channel, installed)
        .and_then(|tag| sunrise_launcher_domain::GameLine::of_tag(tag))
        .unwrap_or_else(sunrise_launcher_domain::GameLine::legacy);
    sunrise_update_for_line(releases, installed, &line, channel)
}

/// The newest launcher release with an archive for this platform, if newer than this launcher ([`own_tag`]).
pub fn launcher_update(releases: &[Release]) -> Option<Release> {
    launcher_update_from(releases, &own_tag())
}

pub(super) fn launcher_update_from(releases: &[Release], own: &str) -> Option<Release> {
    releases
        .iter()
        .find(|r| r.asset.is_some())
        .filter(|r| compare_versions(&r.tag, own).is_gt())
        .cloned()
}

/// Both release lists and both update kinds: static game releases published before launcher
/// updates and SDK lookups, and neither feed's failure stopping the other's check.
pub fn releases_and_updates(on_releases: impl FnMut(Result<Vec<Release>, String>)) -> Updates {
    let target = crate::instances::selection().ok().and_then(|instance| {
        instance
            .version
            .is_none()
            .then_some((instance.game_line, instance.channel))
    });
    releases_and_updates_core(
        || Ok(release_list()?),
        installed,
        |offers, versions| {
            target
                .as_ref()
                .and_then(|(line, channel)| {
                    sunrise_update_for_line(offers, versions, line, *channel)
                })
                .cloned()
        },
        || checked_launcher_update(crate::github::CachePolicy::PreferCache),
        on_releases,
        |candidates, target| {
            let base = crate::native_mods::sdk_cache::Base::from_env();
            let keys = sunrise_launcher_release_verify::trusted_keys_for(GAME_REPO);
            check_sdk_offers(candidates, target, &base, &keys)
        },
    )
}

#[cfg(test)]
pub(super) fn releases_and_updates_with(
    load: impl FnOnce() -> Result<Vec<serde_json::Value>, String>,
    installed: impl FnOnce() -> Vec<String>,
    channel: Option<crate::instances::Channel>,
    launcher: impl FnOnce() -> Result<Option<Release>, LauncherCheckError>,
    on_releases: impl FnMut(Result<Vec<Release>, String>),
) -> Updates {
    releases_and_updates_with_sdk(
        load,
        installed,
        channel,
        launcher,
        on_releases,
        |candidates, target| {
            let base = crate::native_mods::sdk_cache::Base::from_env();
            let keys = sunrise_launcher_release_verify::trusted_keys_for(GAME_REPO);
            check_sdk_offers(candidates, target, &base, &keys)
        },
    )
}

#[cfg(test)]
pub(super) fn releases_and_updates_with_sdk(
    load: impl FnOnce() -> Result<Vec<serde_json::Value>, String>,
    installed: impl FnOnce() -> Vec<String>,
    channel: Option<crate::instances::Channel>,
    launcher: impl FnOnce() -> Result<Option<Release>, LauncherCheckError>,
    on_releases: impl FnMut(Result<Vec<Release>, String>),
    resolve_sdk: impl FnOnce(&mut [Release], &str) -> bool,
) -> Updates {
    releases_and_updates_core(
        load,
        installed,
        |offers, versions| {
            channel
                .and_then(|c| sunrise_update(offers, versions, c))
                .cloned()
        },
        launcher,
        on_releases,
        resolve_sdk,
    )
}

fn releases_and_updates_core(
    load: impl FnOnce() -> Result<Vec<serde_json::Value>, String>,
    installed: impl FnOnce() -> Vec<String>,
    pick_update: impl Fn(&[Release], &[String]) -> Option<Release>,
    launcher: impl FnOnce() -> Result<Option<Release>, LauncherCheckError>,
    mut on_releases: impl FnMut(Result<Vec<Release>, String>),
    resolve_sdk: impl FnOnce(&mut [Release], &str) -> bool,
) -> Updates {
    let mut updates = Updates::default();
    let mut pending_sdk = None;
    let mut installed_versions = None;
    match load() {
        Ok(list) => {
            let settings = Settings::load();
            let (candidates, target) = game_releases_candidates(&list, &settings);
            let has_sdk = target.is_some() && candidates.iter().any(is_sdk_candidate);
            let static_offers = if has_sdk {
                static_only_offers(&candidates)
            } else {
                candidates.clone()
            };
            let versions = installed();
            updates.sunrise = pick_update(&static_offers, &versions);
            on_releases(Ok(static_offers));
            if let Some(target) = target.filter(|_| has_sdk) {
                pending_sdk = Some((candidates, target));
                installed_versions = Some(versions);
            }
        }
        Err(e) => {
            on_releases(Err(e.clone()));
            updates.sunrise_error = Some(e);
        }
    }
    match launcher() {
        Ok(release) => updates.launcher = release,
        Err(e) => updates.launcher_error = Some(e),
    }
    if let (Some((mut candidates, target)), Some(versions)) = (pending_sdk, installed_versions) {
        if resolve_sdk(&mut candidates, target) {
            updates.sunrise = pick_update(&candidates, &versions);
            on_releases(Ok(candidates));
        }
    }
    updates
}

/// A fresh release-list request for both kinds of update (plus older-launcher fallback if needed).
pub fn check_updates() -> Updates {
    releases_and_updates(|_| {})
}

#[cfg(test)]
mod tests;
