//! What the release list says a download must hold, compared with the signed files it came with.
use super::{release_selection, ProveError, Release};

/// A release's published commit and the SHA-256 of its `SHA256SUMS`, where the release list knows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReleasePins {
    pub(crate) commit: Option<String>,
    pub(crate) sums: Option<String>,
}

impl ReleasePins {
    pub(crate) fn of(release: &Release) -> Self {
        let source = release.nightly.as_deref().unwrap_or(&release.tag);
        let commit = release_selection::release_commit(source, release.target_commitish.as_deref());
        Self {
            commit: commit.map(str::to_owned),
            sums: release.indexed.as_ref().map(|build| build.sums.clone()),
        }
    }
}

/// Requires `actual`, a verified `SHA256SUMS`, to be the `pinned` one or the one `refresh` reports now.
pub(in crate::backend) fn check_sums(
    tag: &str,
    pinned: Option<&str>,
    actual: &str,
    refresh: impl FnOnce() -> Option<String>,
) -> Result<(), ProveError> {
    let Some(pinned) = pinned.filter(|pinned| *pinned != actual) else {
        return Ok(());
    };
    // A rolling tag, or one still gaining a platform, can change after the index was read.
    let current = refresh();
    crate::elog!(
        "{tag}: its SHA256SUMS is {actual}, not the release index's {pinned}; asked again: {}",
        current.as_deref().unwrap_or("no answer")
    );
    if current.as_deref() == Some(actual) {
        return Ok(());
    }
    Err(ProveError(crate::i18n::trf(
        "{version} has just changed or is still being published, so it wasn't installed. Try again in a few minutes.",
        &[("version", tag)],
    )))
}

#[cfg(test)]
mod tests;
