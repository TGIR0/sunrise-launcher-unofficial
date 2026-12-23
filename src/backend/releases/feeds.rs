//! Where release rows come from: the signed release index first, GitHub's API when it can't be used,
//! and one exact release when neither lists it.
use super::{exact_game_releases_with, game_releases_with, is_source_tag};
use crate::backend::release_index::{self, Fallback};
use crate::backend::release_selection::by_tag;
use crate::backend::{Release, GAME_REPO, LAUNCHER_REPO};
use crate::github::CachePolicy;
use serde_json::Value;
use sunrise_launcher_release_verify::index::ReleaseIndex;
use sunrise_launcher_release_verify::{channel_tag_for, parse_build, Channel};

/// Why releases couldn't be read, as shown to the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FeedError(pub(super) String);

impl std::fmt::Display for FeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FeedError {}

impl From<FeedError> for String {
    fn from(error: FeedError) -> Self {
        error.0
    }
}

/// The game's published releases as the index lists them, else as GitHub or its mirror does.
/// A release missing here can still exist: see [`release_rows_for`].
pub(in crate::backend) fn release_list() -> Result<Vec<Value>, FeedError> {
    game_rows_or(release_index::load(CachePolicy::PreferCache), || {
        crate::github::release_list(GAME_REPO, CachePolicy::PreferCache).map_err(FeedError)
    })
}

/// `load` has already logged why an index can't be used.
pub(in crate::backend) fn game_rows_or<E>(
    index: Result<ReleaseIndex, E>,
    api: impl FnOnce() -> Result<Vec<Value>, FeedError>,
) -> Result<Vec<Value>, FeedError> {
    match index {
        Ok(index) => Ok(release_index::game_rows(&index)),
        Err(_) => api(),
    }
}

/// [`release_list`] and, when it has no release tagged `source_tag` (the GitHub tag, so a Nightly's
/// dated tag rather than its build ID), that release itself.
pub(crate) fn release_rows_for(source_tag: &str) -> Result<Vec<Value>, FeedError> {
    with_exact(release_list()?, source_tag, |tag| {
        release_row(GAME_REPO, tag)
    })
}

/// [`release_list`] with the build `tag` (a build ID or a GitHub tag) in it, if it is published.
pub(in crate::backend) fn release_rows_for_build(tag: &str) -> Result<Vec<Value>, FeedError> {
    with_build(release_list()?, tag, |source| {
        release_row(GAME_REPO, source)
    })
}

pub(super) fn with_build(
    list: Vec<Value>,
    tag: &str,
    fetch: impl FnOnce(&str) -> Result<Option<Value>, FeedError>,
) -> Result<Vec<Value>, FeedError> {
    if find_build(&list, tag).is_some() {
        return Ok(list);
    }
    with_exact(list, &source_tag_of(tag), fetch)
}

pub(super) fn with_exact(
    mut list: Vec<Value>,
    source_tag: &str,
    fetch: impl FnOnce(&str) -> Result<Option<Value>, FeedError>,
) -> Result<Vec<Value>, FeedError> {
    let named = |row: &Value| row["tag_name"].as_str() == Some(source_tag);
    // Only a well-formed tag goes into an API address: this one can be what the player typed.
    if is_source_tag(source_tag) && !list.iter().any(named) {
        list.extend(fetch(source_tag)?.filter(named));
    }
    Ok(list)
}

/// The GitHub tag that keeps build `tag`: a Nightly build's dated tag, any other tag itself.
fn source_tag_of(tag: &str) -> String {
    parse_build(Channel::Nightly, tag).map_or_else(
        || tag.to_owned(),
        |build| {
            let rolling = channel_tag_for(Channel::Nightly, build.game);
            format!("{rolling}-{}", build.date)
        },
    )
}

/// The build `tag` names in `list`, a dated Nightly included, without looking at its files.
pub(in crate::backend) fn find_build(list: &[Value], tag: &str) -> Option<Release> {
    by_tag(&game_releases_with(list, &[]), tag)
        .or(by_tag(&exact_game_releases_with(list, &[]), tag))
        .cloned()
}

/// GitHub's answer for the one release tagged `tag` in `repo`; None when there is none.
pub(in crate::backend) fn release_row(repo: &str, tag: &str) -> Result<Option<Value>, FeedError> {
    let api = crate::github::API;
    crate::github::json_optional(&format!("{api}/repos/{repo}/releases/tags/{tag}"))
        .map_err(FeedError)
}

/// `release` with the notes `fetch` gives for its GitHub tag: the index leaves them out.
pub(in crate::backend) fn with_notes(
    mut release: Release,
    fetch: impl FnOnce(&str) -> Result<Option<Value>, FeedError>,
) -> Result<Release, FeedError> {
    let source = release.nightly.as_deref().unwrap_or(&release.tag);
    let row = fetch(source)?.ok_or_else(|| {
        FeedError(crate::i18n::trf(
            "No Sunrise release is tagged {tag}.",
            &[("tag", source)],
        ))
    })?;
    release.body = super::notes_of(&row);
    Ok(release)
}

/// This launcher's release rows, and whether they came from the index, which has no notes.
pub(super) struct LauncherFeed {
    pub rows: Vec<Value>,
    pub indexed: bool,
}

pub(super) fn launcher_feed(policy: CachePolicy) -> Result<LauncherFeed, FeedError> {
    let index = launcher_index(
        policy,
        || release_index::load(policy),
        || release_index::load_fresh(Fallback::GithubApi),
    );
    launcher_feed_from(index, || {
        crate::github::release_list(LAUNCHER_REPO, policy).map_err(FeedError)
    })
}

/// A manual check must not call an old answer a successful check, so it never takes a saved index.
fn launcher_index<T>(
    policy: CachePolicy,
    saved_or_fresh: impl FnOnce() -> T,
    fresh: impl FnOnce() -> T,
) -> T {
    match policy {
        CachePolicy::PreferCache => saved_or_fresh(),
        CachePolicy::Revalidate => fresh(),
    }
}

fn launcher_feed_from<E>(
    index: Result<ReleaseIndex, E>,
    api: impl FnOnce() -> Result<Vec<Value>, FeedError>,
) -> Result<LauncherFeed, FeedError> {
    Ok(match index {
        Ok(index) => LauncherFeed {
            rows: release_index::launcher_rows(&index),
            indexed: true,
        },
        Err(_) => LauncherFeed {
            rows: api()?,
            indexed: false,
        },
    })
}

impl LauncherFeed {
    /// The offer with its notes for the update sheet; it stands without them.
    pub fn with_notes(&self, release: Release) -> Release {
        self.with_notes_from(release, |tag| release_row(LAUNCHER_REPO, tag))
    }

    pub fn with_notes_from(
        &self,
        release: Release,
        fetch: impl FnOnce(&str) -> Result<Option<Value>, FeedError>,
    ) -> Release {
        if !self.indexed || !release.body.is_empty() {
            return release;
        }
        with_notes(release.clone(), fetch).unwrap_or_else(|error| {
            crate::elog!(
                "launcher-notes: fallback=none tag={} detail=\"{}\"",
                release.tag,
                crate::launcher_log::safe_error(&error.0)
            );
            release
        })
    }
}

#[cfg(test)]
mod tests;
