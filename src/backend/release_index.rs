//! Sunrise's signed release index: every build and launcher release in one file, read without GitHub's API.
//!
//! The index is for discovery only: an install still checks the release's own signature. The last
//! accepted index and the highest serial are kept outside `cache/`, so clearing caches doesn't let
//! an older index pass. Whatever stands in for the index is logged, never used silently.
use super::{data_dir, http, GAME_REPO};
use crate::github::{CachePolicy, FRESH_SECS};
use std::io::Read;
use std::time::Duration;
use store::{Kept, Store, StoreError};
use sunrise_launcher_release_verify::{
    index::{self, IndexError, ReleaseIndex},
    trusted_keys_for, PublicKey,
};

mod rows;
mod store;

/// Its folder in the launcher's data folder.
const FOLDER: &str = "release-index";
/// Each asset is briefly absent while the publisher renames it into place, and its signature can
/// be from a moment before.
const RETRY_WAIT: Duration = Duration::from_secs(2);

/// No index can be used. The log already says why, and what is used instead.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LoadError(Reason);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the release index can't be used: {}", self.0.as_str())
    }
}

impl std::error::Error for LoadError {}

/// What is used when the current index can't be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fallback {
    LastGood,
    GithubApi,
    /// Nothing stands in for it.
    Nothing,
}

impl Fallback {
    fn as_str(self) -> &'static str {
        match self {
            Self::LastGood => "last-good",
            Self::GithubApi => "github-api",
            Self::Nothing => "none",
        }
    }
}

/// The index, from the network, or the saved copy while it is less than [`FRESH_SECS`] old.
/// [`CachePolicy::Revalidate`] always asks the network; with either policy an unusable answer
/// falls back to the last good copy, logged. On an error the caller reads GitHub's API, which is
/// what the log says.
pub(crate) fn load(policy: CachePolicy) -> Result<ReleaseIndex, LoadError> {
    online(|client| client.load(policy))
}

/// The index as the network gives it now, never a saved copy. `otherwise` is what the caller
/// turns to on an error, for the log.
pub(crate) fn load_fresh(otherwise: Fallback) -> Result<ReleaseIndex, LoadError> {
    online(|client| client.load_fresh(otherwise))
}

/// The game's builds in `index`, shaped as GitHub's release list, plus `indexed`.
pub(crate) fn game_rows(index: &ReleaseIndex) -> Vec<serde_json::Value> {
    let (rows, too_new) = rows::game(index, rows::this_launcher().as_ref());
    if !too_new.is_empty() {
        crate::elog!(
            "release-index: sdk-offers=withheld reason=launcher-too-old builds={}",
            too_new.join(",")
        );
    }
    rows
}

/// This launcher's releases in `index`, shaped as the launcher repository's release list.
pub(crate) fn launcher_rows(index: &ReleaseIndex) -> Vec<serde_json::Value> {
    rows::launcher(index)
}

/// The SHA-256 the current index gives for the `SHA256SUMS` of build `tag` published under `source`,
/// after asking for the index again: a saved one can be older than a release that just changed.
pub(crate) fn current_sums(source: &str, tag: &str) -> Option<String> {
    let index = load_fresh(Fallback::Nothing).ok()?;
    rows::sums(&index, source, tag)
}

/// Why the current index can't be used, as the log names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Reason {
    NotFound,
    Network,
    BadSignature,
    TooLarge,
    Malformed,
    WrongKind,
    WrongRepository,
    UnsupportedSchema,
    Rollback,
    Store,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not-found",
            Self::Network => "network",
            Self::BadSignature => "bad-signature",
            Self::TooLarge => "too-large",
            Self::Malformed => "malformed",
            Self::WrongKind => "wrong-kind",
            Self::WrongRepository => "wrong-repository",
            Self::UnsupportedSchema => "unsupported-schema",
            Self::Rollback => "rollback",
            Self::Store => "store",
        }
    }
}

#[derive(Debug)]
enum Failure {
    /// The release has no such file (404).
    NotFound(&'static str),
    Network(String),
    Index(IndexError),
    Store(StoreError),
}

impl Failure {
    fn reason(&self) -> Reason {
        match self {
            Self::NotFound(_) => Reason::NotFound,
            Self::Network(_) => Reason::Network,
            Self::Store(_) => Reason::Store,
            Self::Index(error) => match error {
                IndexError::TooLarge { .. } => Reason::TooLarge,
                IndexError::NoKeys | IndexError::BadSignature => Reason::BadSignature,
                IndexError::Malformed(_) => Reason::Malformed,
                IndexError::WrongKind(_) => Reason::WrongKind,
                IndexError::WrongRepository(_) => Reason::WrongRepository,
                IndexError::UnsupportedSchema(_) => Reason::UnsupportedSchema,
                IndexError::Rollback { .. } => Reason::Rollback,
            },
        }
    }

    /// What the log says of it. Only a network or disk error's text can hold an address or a local
    /// path; an index error quotes nothing but a file one of our keys signed.
    fn detail(&self) -> String {
        match self {
            Self::NotFound(file) => format!("{file} answered 404"),
            Self::Network(error) => crate::launcher_log::safe_error(error),
            Self::Store(StoreError::Io(error)) => {
                crate::launcher_log::safe_error(&error.to_string())
            }
            Self::Store(StoreError::Damaged) => "the saved copy is damaged".into(),
            Self::Index(error) => error.to_string(),
        }
    }

    /// Whether it can come from reading the index while it is being replaced.
    fn passes_soon(&self) -> bool {
        matches!(
            self,
            Self::NotFound(_) | Self::Index(IndexError::BadSignature)
        )
    }
}

/// The log's line when `fallback` is used in place of the current index. `serial` is the highest accepted.
fn diagnostic(fallback: Fallback, reason: Reason, serial: Option<u64>, detail: &str) -> String {
    let serial = serial.map_or_else(|| "-".to_owned(), |serial| serial.to_string());
    format!(
        "release-index: fallback={} reason={} serial={serial} detail={detail:?}",
        fallback.as_str(),
        reason.as_str()
    )
}

/// One of the index's files over the network, at most a byte over `limit`: enough to refuse it as too large.
fn download(file: &'static str, limit: usize) -> Result<Vec<u8>, Failure> {
    let response = http::get_unless_missing(&crate::signed::asset_url(index::TAG, file))
        .map_err(Failure::Network)?
        .ok_or(Failure::NotFound(file))?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|error| Failure::Network(error.to_string()))?;
    Ok(body)
}

fn online<T>(run: impl FnOnce(&Client<'_>) -> T) -> T {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    run(&Client {
        store: Store::new(data_dir().join(FOLDER)),
        keys: &trusted_keys_for(GAME_REPO),
        now,
        fetch: &download,
        sleep: &std::thread::sleep,
        log: &|line| crate::elog!("{line}"),
    })
}

/// Reads the index with everything outside it passed in.
struct Client<'a> {
    store: Store,
    keys: &'a [PublicKey],
    /// Unix seconds.
    now: u64,
    /// One of the index's files, cut off past the given limit.
    fetch: &'a dyn Fn(&'static str, usize) -> Result<Vec<u8>, Failure>,
    sleep: &'a dyn Fn(Duration),
    log: &'a dyn Fn(&str),
}

/// What is on disk, its copy of the index verified again.
struct Saved {
    index: Option<ReleaseIndex>,
    /// The highest serial accepted: nothing below it passes.
    floor: Option<u64>,
    checked: u64,
    attempted: u64,
    /// Why the last attempt failed; None when it succeeded.
    failure: Option<Reason>,
}

impl Client<'_> {
    fn load(&self, policy: CachePolicy) -> Result<ReleaseIndex, LoadError> {
        let mut saved = self.saved(Fallback::GithubApi)?;
        if policy == CachePolicy::PreferCache {
            if self.recent(saved.checked) {
                if let Some(index) = saved.index.take() {
                    return Ok(index);
                }
            }
            if let Some(reason) = saved.failure.filter(|_| self.recent(saved.attempted)) {
                let ago = self.now - saved.attempted;
                let detail = format!("not asked again: the last attempt failed {ago} s ago");
                return self.fall_back(saved, reason, &detail);
            }
        }
        self.refresh(&mut saved)
            .or_else(|failure| self.fall_back(saved, failure.reason(), &failure.detail()))
    }

    fn load_fresh(&self, otherwise: Fallback) -> Result<ReleaseIndex, LoadError> {
        let mut saved = self.saved(otherwise)?;
        self.refresh(&mut saved).map_err(|failure| {
            self.say(otherwise, &failure, saved.floor);
            LoadError(failure.reason())
        })
    }

    /// Whether `at` is less than [`FRESH_SECS`] ago. A time later than now (the clock was set back) isn't.
    fn recent(&self, at: u64) -> bool {
        self.now.checked_sub(at).is_some_and(|ago| ago < FRESH_SECS)
    }

    fn say(&self, fallback: Fallback, failure: &Failure, serial: Option<u64>) {
        (self.log)(&diagnostic(
            fallback,
            failure.reason(),
            serial,
            &failure.detail(),
        ));
    }

    fn fall_back(
        &self,
        saved: Saved,
        reason: Reason,
        detail: &str,
    ) -> Result<ReleaseIndex, LoadError> {
        let (fallback, answer) = match saved.index {
            Some(index) => (Fallback::LastGood, Ok(index)),
            None => (Fallback::GithubApi, Err(LoadError(reason))),
        };
        (self.log)(&diagnostic(fallback, reason, saved.floor, detail));
        answer
    }

    /// What is on disk. When it can't be read the floor is unknown, so no index can be accepted:
    /// that is an error, and `otherwise` is what the caller turns to.
    fn saved(&self, otherwise: Fallback) -> Result<Saved, LoadError> {
        let (kept, damaged) = self.store.read().map_err(|error| {
            let failure = Failure::Store(error.into());
            self.say(otherwise, &failure, None);
            LoadError(failure.reason())
        })?;
        if damaged {
            let failure = Failure::Store(StoreError::Damaged);
            self.say(Fallback::Nothing, &failure, kept.serial);
        }
        Ok(self.verified(kept))
    }

    /// `kept` with its copy checked against the current keys; a copy that fails is dropped, its serial kept.
    fn verified(&self, kept: Kept) -> Saved {
        let mut saved = Saved {
            index: None,
            floor: kept.serial,
            checked: kept.checked,
            attempted: kept.attempted,
            failure: kept.failure,
        };
        if kept.json.is_empty() {
            return saved;
        }
        let (json, signature) = (kept.json.as_bytes(), kept.signature.as_bytes());
        match index::verify(json, signature, self.keys, kept.serial) {
            Ok(index) => {
                saved.floor = Some(index.serial);
                saved.index = Some(index);
            }
            Err(error) => {
                let failure = Failure::Index(error);
                let detail = format!("dropped the saved copy: {}", failure.detail());
                let (nothing, reason) = (Fallback::Nothing, failure.reason());
                (self.log)(&diagnostic(nothing, reason, saved.floor, &detail));
                if let Err(error) = self.store.drop_copy(&kept.json) {
                    self.say(nothing, &Failure::Store(error.into()), saved.floor);
                }
            }
        }
        saved
    }

    /// A newly fetched index, kept on disk. On an error `saved` is what is on disk by then.
    fn refresh(&self, saved: &mut Saved) -> Result<ReleaseIndex, Failure> {
        let failure = match self.ask(saved.floor) {
            Ok((index, json, signature)) => {
                match self.store.accept(index.serial, &json, &signature, self.now) {
                    Ok(None) => return Ok(index),
                    // Another launcher accepted a newer one while this was fetched.
                    Ok(Some(accepted)) => Failure::Index(IndexError::Rollback {
                        serial: index.serial,
                        accepted,
                    }),
                    Err(error) => {
                        let failure = Failure::Store(error.into());
                        self.say(Fallback::Nothing, &failure, saved.floor);
                        return Ok(index);
                    }
                }
            }
            Err(failure) => failure,
        };
        match self.store.fail(failure.reason(), self.now) {
            Ok(kept) => *saved = self.verified(kept),
            Err(error) => self.say(
                Fallback::Nothing,
                &Failure::Store(error.into()),
                saved.floor,
            ),
        }
        Err(failure)
    }

    fn ask(&self, floor: Option<u64>) -> Result<(ReleaseIndex, String, String), Failure> {
        match self.ask_once(floor) {
            Err(failure) if failure.passes_soon() => {
                (self.sleep)(RETRY_WAIT);
                self.ask_once(floor)
            }
            answer => answer,
        }
    }

    fn ask_once(&self, floor: Option<u64>) -> Result<(ReleaseIndex, String, String), Failure> {
        let json = (self.fetch)(index::FILE, index::MAX_INDEX_BYTES)?;
        let signature = (self.fetch)(index::SIGNATURE_FILE, index::MAX_SIGNATURE_BYTES)?;
        let index = index::verify(&json, &signature, self.keys, floor).map_err(Failure::Index)?;
        let json = String::from_utf8(json)
            .map_err(|error| Failure::Index(IndexError::Malformed(error.to_string())))?;
        Ok((index, json, text_lines(&signature)))
    }
}

/// The signature lines that are text: any other line is junk the verifier skips.
fn text_lines(signature: &[u8]) -> String {
    let lines: Vec<&str> = signature
        .split(|byte| *byte == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests;
