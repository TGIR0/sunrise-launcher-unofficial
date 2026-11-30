//! The registry's count of installs. Each project and collection may name a counter: a file in
//! the registry's `install-counters` GitHub release whose download count is the number of times
//! players installed it. Installing fetches the counter once, in the background, and ignores
//! whatever comes back; nothing about the player is sent beyond the request itself. The registry's
//! own checks fetch the `.smod`, never a counter, so a count is installs by players alone.
use std::time::Duration;

/// How long a counter request may take before it is dropped.
const TIMEOUT: Duration = Duration::from_secs(10);

/// What a counter counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    Project,
    Collection,
}

impl Counted {
    fn prefix(self) -> &'static str {
        match self {
            Counted::Project => "project",
            Counted::Collection => "collection",
        }
    }
}

/// Whether `url` is the counter for the project or collection `id`: an HTTPS GitHub release
/// asset at `/releases/download/install-counters/<project|collection>-<id>`, short and without
/// whitespace. Anything else in the index is never fetched.
pub fn valid_counter(kind: Counted, id: &str, url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let suffix = format!("/releases/download/install-counters/{}-{id}", kind.prefix());
    let Some(repository) = path.strip_suffix(suffix.as_str()) else {
        return false;
    };
    let mut parts = repository.split('/');
    let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    url.len() < 300
        && !id.is_empty()
        && !url.chars().any(char::is_whitespace)
        && !owner.is_empty()
        && !repo.is_empty()
        && !url.contains(['?', '#'])
}

/// Counts one install of `id` when `url` is its counter: a GET on a background thread that
/// follows the redirect to the asset, drops the answer unread and ignores every failure, so the
/// install never waits on it.
pub fn count(kind: Counted, id: &str, url: &str) {
    if !valid_counter(kind, id, url) {
        return;
    }
    let url = url.to_owned();
    std::thread::spawn(move || {
        let Ok(agent) = crate::proxy::agent("install-counters", &url, |builder| {
            builder.timeout(TIMEOUT).redirects(5)
        }) else {
            return;
        };
        let _ = agent
            .get(&url)
            .set("User-Agent", crate::proxy::USER_AGENT)
            .call();
    });
}

#[cfg(test)]
mod tests;
