//! What a check or an update of packs says, from what it did: the pure part, so the words and
//! the scope of "Offer skipped again" are tested without a window.
use super::packs::{Coverage, Updated};
use super::*;

/// What a pack check amounts to for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Some packs were asked about; `missed` more couldn't be (a lookup failed, or the pack was
    /// added from a file and has no record to ask with).
    Checked { missed: usize },
    /// Nothing could be asked about: the sentence says why.
    Unable(String),
}

/// `total` packs are listed on the tab; `coverage` is what the check managed to ask about.
pub(crate) fn verdict(total: usize, coverage: &Coverage) -> Verdict {
    if coverage.checked == 0 {
        return Verdict::Unable(match &coverage.reason {
            Some(why) => trf("Couldn't check for updates: {error}", &[("error", why)]),
            None => tr("These packs were added from files, so they can't be checked for updates.")
                .to_owned(),
        });
    }
    let unlisted = total.saturating_sub(coverage.checked + coverage.failed);
    Verdict::Checked {
        missed: coverage.failed + unlisted,
    }
}

/// The button's tooltip after a check that found nothing to update.
pub(crate) fn up_to_date_text(missed: usize) -> String {
    if missed == 0 {
        tr("Up to date").to_owned()
    } else {
        trf(
            "Up to date · {count} couldn't be checked",
            &[("count", &missed.to_string())],
        )
    }
}

/// The toast after updating packs: what succeeded and, beside it, what failed.
pub(crate) fn update_text(updated: &Updated) -> String {
    let done = match updated.done {
        0 if !updated.failures.is_empty() => None,
        1 => Some(tr("Updated 1 pack.").to_owned()),
        n => Some(trf("Updated {count} packs.", &[("count", &n.to_string())])),
    };
    let failed = updated.failures.first().map(|why| {
        trf(
            "{count} failed: {error}",
            &[
                ("count", &updated.failures.len().to_string()),
                ("error", why),
            ],
        )
    });
    match (done, failed) {
        (Some(done), Some(failed)) => format!("{done} {failed}"),
        (Some(text), None) | (None, Some(text)) => text,
        (None, None) => String::new(),
    }
}

/// The installed things a check's own scope offers again once the skips are cleared: the mods
/// for the mods' check, the packs the check read for a pack check. The mods are read only when
/// the scope is the mods'.
pub(crate) fn rescope(
    scope: Option<Kind>,
    packs: &[Found],
    mods: impl FnOnce() -> Vec<Found>,
) -> Vec<Found> {
    match scope {
        None => mods(),
        Some(_) => packs.to_vec(),
    }
}
