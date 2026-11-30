//! Check for updates on Home's Packs and Shaders tabs. A pack the browser installed from
//! Modrinth has its project and version in `mod-browser.json`, so it can be asked about like a
//! mod; a pack the player copied in from a file has no such record and is never listed, so what the
//! check could and couldn't ask about is counted (`Coverage`) and said, not hidden.
use super::Found;
use std::collections::BTreeSet;
use std::path::Path;
use sunrise_launcher::browser::installed::{self, Installed, PackUpdate};
use sunrise_launcher::browser::{Kind, SourceId};

/// What a check could ask about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Coverage {
    /// Packs Modrinth answered for (with or without a newer release).
    pub(crate) checked: usize,
    /// Packs the browser installed whose lookup failed.
    pub(crate) failed: usize,
    /// The first lookup failure's reason.
    pub(crate) reason: Option<String>,
}

/// What a check read: the packs it could ask about, and how that went.
#[derive(Clone, Debug, Default)]
pub(crate) struct Checked {
    pub(crate) found: Vec<Found>,
    pub(crate) coverage: Coverage,
}

/// Asks Modrinth about each pack of `kind` the browser installed. A pack that can't be asked
/// about is left out of `found` and counted: a lookup that failed in `coverage`, a pack with no
/// record (added from a file, or from the Sunrise registry) by the caller, which knows how many
/// packs the tab lists.
pub(crate) fn check(home: &Path, kind: Kind, game: &str) -> Checked {
    let entries: Vec<_> = Installed::load(home)
        .entries
        .into_iter()
        .filter(|entry| entry.kind == kind && entry.source != SourceId::Sunrise)
        .collect();
    let mut out = Checked::default();
    for entry in &entries {
        let update = match installed::update_pack(home, entry, game, true, &|_, _| {}) {
            Ok(PackUpdate::Available(number)) => Some(number),
            Ok(_) => None,
            Err(why) => {
                out.coverage.failed += 1;
                out.coverage.reason.get_or_insert(why);
                continue;
            }
        };
        out.coverage.checked += 1;
        out.found.push(Found {
            id: entry.project.clone(),
            name: entry.title.clone(),
            project: None,
            current: entry.number.clone(),
            update,
            ..Found::default()
        });
    }
    out
}

/// What an update of several packs did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Updated {
    pub(crate) done: usize,
    pub(crate) failures: Vec<String>,
}

/// Updates the packs of `kind` whose project is in `projects`, one after another. A pack that
/// fails doesn't stop the rest, and what succeeded is still reported.
pub(crate) fn update(home: &Path, kind: Kind, game: &str, projects: &BTreeSet<String>) -> Updated {
    let entries: Vec<_> = Installed::load(home)
        .entries
        .into_iter()
        .filter(|entry| entry.kind == kind && projects.contains(&entry.project))
        .collect();
    let mut out = Updated::default();
    for entry in &entries {
        match installed::update_pack(home, entry, game, false, &|_, _| {}) {
            Ok(PackUpdate::Updated(list)) => out.done += list.len().max(1),
            Ok(_) => {}
            Err(why) => out.failures.push(why),
        }
    }
    out
}
