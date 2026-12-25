//! Where release rows come from: the signed release index first, GitHub's API when it can't be used,
//! and one exact release when neither lists it.
use super::{exact_game_releases_with, game_releases_with, is_source_tag, signed_launcher_offer};
use crate::backend::release_index::{self, Client, Fallback, Unusable};
use crate::backend::release_selection::by_tag;
use crate::backend::{LauncherCheckError, Release, GAME_REPO, LAUNCHER_REPO};
use crate::github::CachePolicy;
use serde_json::Value;
use sunrise_launcher_release_verify::index::ReleaseIndex;
use sunrise_launcher_release_verify::{channel_tag_for, parse_build, Channel, PublicKey};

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

type ReadList<'a> = dyn Fn(&str, CachePolicy) -> Result<Vec<Value>, FeedError> + 'a;
type ReadRelease<'a> = dyn Fn(&str, &str) -> Result<Option<Value>, FeedError> + 'a;

/// Where rows are read, passed in.
pub(super) struct Feeds<'a> {
    pub index: &'a Client<'a>,
    /// A repository's release list from GitHub's API.
    pub list: &'a ReadList<'a>,
    /// One release of a repository by its tag, from GitHub's API.
    pub release: &'a ReadRelease<'a>,
}

pub(super) fn online<T>(run: impl FnOnce(&Feeds<'_>) -> T) -> T {
    release_index::online(|index| {
        run(&Feeds {
            index,
            list: &|repo, policy| crate::github::release_list(repo, policy).map_err(FeedError),
            release: &release_row,
        })
    })
}

/// The game's published releases as the index lists them, else as GitHub or its mirror does.
/// A release missing here can still exist: see [`release_rows_for`].
pub(in crate::backend) fn release_list() -> Result<Vec<Value>, FeedError> {
    online(|feeds| feeds.game())
}

impl Feeds<'_> {
    /// The game's releases. A copy of the index stands in for it only briefly and while it is out
    /// of reach; an index this launcher refuses must not freeze the list.
    pub fn game(&self) -> Result<Vec<Value>, FeedError> {
        let policy = CachePolicy::PreferCache;
        let rows = |index: &ReleaseIndex| self.index.game_rows(index);
        let unusable = match self.index.load(policy) {
            Ok(index) => return Ok(rows(&index)),
            Err(unusable) => unusable,
        };
        if self.index.stands_in(&unusable) {
            if let Some(saved) = &unusable.saved {
                self.index.say(Fallback::LastGood, &unusable);
                return Ok(rows(&saved.index));
            }
        }
        self.api_first(GAME_REPO, policy, unusable, rows)
    }

    /// The launcher's releases. No copy of the index hides a newer launcher while GitHub answers,
    /// and a manual check never uses one: it must not call an old answer a successful check.
    pub fn launcher(&self, policy: CachePolicy) -> Result<Vec<Value>, FeedError> {
        match self.index.load(policy) {
            Ok(index) => {
                let rows = release_index::launcher_rows(&index);
                // Forks publish launcher releases outside Sunrise's signed index, so query
                // LAUNCHER_REPO directly when the index lists no release for it.
                if rows.is_empty() {
                    return (self.list)(LAUNCHER_REPO, policy);
                }
                Ok(rows)
            }
            Err(unusable) => {
                let rows = release_index::launcher_rows;
                self.api_first(LAUNCHER_REPO, policy, unusable, rows)
            }
        }
    }

    /// GitHub's list of `repo`, or its own copy when that is newer than the index's; else the
    /// rows of the index's copy, unless `policy` wants only a current answer. Logs which.
    fn api_first(
        &self,
        repo: &str,
        policy: CachePolicy,
        mut unusable: Unusable,
        rows: impl Fn(&ReleaseIndex) -> Vec<Value>,
    ) -> Result<Vec<Value>, FeedError> {
        let saved = unusable.saved.take();
        let saved = saved.filter(|_| policy != CachePolicy::Revalidate);
        let policy = saved
            .as_ref()
            .map_or(policy, |saved| CachePolicy::NotOlderThan(saved.checked));
        let answer = (self.list)(repo, policy);
        if let Err(error) = &answer {
            unusable.api_failed(&error.0);
        }
        let (used, answer) = match (answer, saved) {
            (Ok(list), _) => (Fallback::GithubApi, Ok(list)),
            (Err(error), Some(saved)) => {
                let fallback = rows(&saved.index);
                if fallback.is_empty() {
                    (Fallback::Nothing, Err(error))
                } else {
                    (Fallback::LastGood, Ok(fallback))
                }
            }
            (Err(error), None) => (Fallback::Nothing, Err(error)),
        };
        self.index.say(used, &unusable);
        answer
    }

    /// The newer launcher to offer, checked and with its notes for the update sheet.
    pub fn launcher_offer(
        &self,
        policy: CachePolicy,
        asset: Option<&str>,
        keys: &[PublicKey],
        fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<Option<Release>, LauncherCheckError> {
        let list = self
            .launcher(policy)
            .map_err(|error| LauncherCheckError::Unavailable(error.into()))?;
        let Some(asset) = asset else {
            return Ok(None);
        };
        let current = |tag: &str| self.index.current_launcher_sums(tag);
        let offer = signed_launcher_offer(&list, asset, keys, fetch, current)?;
        Ok(offer.map(|release| self.with_launcher_notes(release)))
    }

    /// `release` with the notes the index leaves out; the offer stands without them.
    fn with_launcher_notes(&self, release: Release) -> Release {
        if release.indexed.is_none() || !release.body.is_empty() {
            return release;
        }
        let noted = with_notes(release.clone(), |tag| (self.release)(LAUNCHER_REPO, tag));
        noted.unwrap_or_else(|error| {
            crate::elog!(
                "launcher-notes: fallback=none tag={} detail=\"{}\"",
                release.tag,
                crate::launcher_log::safe_error(&error.0)
            );
            release
        })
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

/// `release` with the notes `fetch` gives for its GitHub tag: the index leaves them out. A rolling
/// tag can have moved on to another build, whose notes aren't this one's: then there are none.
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
    if is_row_of(&row, &release) {
        release.body = super::notes_of(&row);
    } else {
        crate::elog!(
            "release-notes: fallback=none tag={} detail=\"{source} now holds {:?}\"",
            release.tag,
            row["name"].as_str().unwrap_or_default()
        );
    }
    Ok(release)
}

/// Whether GitHub's `row` is still the build `release` was listed as.
fn is_row_of(row: &Value, release: &Release) -> bool {
    match release.nightly.as_deref() {
        Some(source) => find_build(std::slice::from_ref(row), source)
            .is_some_and(|published| published.tag == release.tag),
        None => row["tag_name"].as_str() == Some(&release.tag),
    }
}

#[cfg(test)]
mod tests;
