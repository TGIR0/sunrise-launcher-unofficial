//! Getting back what the launcher moved to the trash: the Undo on its toasts. The system's trash
//! is searched for the item by where it came from, the newest copy that went there after the
//! launcher sent it; with `SUNRISE_LAUNCHER_TRASH` set, the copy is taken back out of that folder
//! instead, so a test run never touches the real trash.
//!
//! macOS's trash can't be searched or emptied back by an app (the `trash` crate has no
//! `os_limited` there), so [`can_restore`] is false and the launcher opens the Trash instead.
// On macOS only a test run's folder is searched; the matching is for the other systems.
#![cfg_attr(target_os = "macos", allow(dead_code))]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How far before the launcher's clock said "now" a trash entry may be dated and still be the
/// one it sent: the system dates it in whole seconds, some in local time read back.
const SLACK: i64 = 5;

/// Where an item was when it went to the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// It went from this path.
    At(PathBuf),
    /// It went, called `name`, from some folder directly inside `root`: a profile, which is
    /// moved into a private folder of its own before it goes.
    Inside { root: PathBuf, name: OsString },
}

impl Origin {
    /// The item's own name, as the trash keeps it.
    fn name(&self) -> Option<OsString> {
        match self {
            Origin::At(path) => path.file_name().map(OsString::from),
            Origin::Inside { name, .. } => Some(name.clone()),
        }
    }

    /// Whether a trash entry that came from `original` is this item.
    fn matches(&self, original: &Path) -> bool {
        match self {
            Origin::At(path) => {
                same(original, path) || canonical(path).is_some_and(|c| same(original, &c))
            }
            Origin::Inside { root, name } => {
                original.file_name() == Some(name.as_os_str())
                    && original
                        .parent()
                        .and_then(Path::parent)
                        .is_some_and(|parent| {
                            same(parent, root)
                                || canonical_dir(root).is_some_and(|c| same(parent, &c))
                        })
            }
        }
    }
}

/// One thing the launcher moved to the trash, as it can find it there again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trashed {
    pub origin: Origin,
    /// Where it goes back to (for [`Origin::At`], where it was).
    pub home: PathBuf,
    /// The launcher's [`clock`] just before it sent it: an older copy in the trash isn't it.
    pub since: i64,
}

impl Trashed {
    /// What went to the trash from `path`, sent at `since` or after.
    pub fn at(path: PathBuf, since: i64) -> Self {
        Self {
            origin: Origin::At(path.clone()),
            home: path,
            since,
        }
    }
}

/// Why something couldn't be put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreError {
    /// Something is at the path already; nothing was overwritten.
    Occupied(PathBuf),
    /// The trash no longer has it (emptied, or put back by hand): the path it was going to.
    Missing(PathBuf),
    /// This system's trash can't give things back (macOS).
    Unsupported,
    /// Anything else, as the system said it.
    Failed(String),
}

/// Seconds since 1970 now: taken before something goes to the trash, for [`Trashed::since`].
pub fn clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Whether [`restore`] can put things back here: everywhere but macOS, and on a test run.
pub fn can_restore() -> bool {
    seam_dir().is_some() || cfg!(not(target_os = "macos"))
}

/// Puts `items` back where they were, out of the system's trash, or out of
/// `SUNRISE_LAUNCHER_TRASH` when it is set. Nothing is overwritten: a path that is taken stops
/// it before anything moves.
pub fn restore(items: &[Trashed]) -> Result<(), RestoreError> {
    if let Some(item) = items.iter().find(|item| taken(&item.home)) {
        return Err(RestoreError::Occupied(item.home.clone()));
    }
    match seam_dir() {
        Some(dir) => items.iter().try_for_each(|item| from_folder(item, &dir)),
        None => system_restore(items),
    }
}

fn seam_dir() -> Option<PathBuf> {
    std::env::var_os(super::TRASH_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Takes `item` back out of a test run's trash folder: the copy [`super::to_folder`] put there
/// last, under its own name or the highest "name N".
pub(super) fn from_folder(item: &Trashed, dir: &Path) -> Result<(), RestoreError> {
    let missing = || RestoreError::Missing(item.home.clone());
    let name = item.origin.name().ok_or_else(missing)?;
    let name = name.to_string_lossy().into_owned();
    let entries = std::fs::read_dir(dir).map_err(|_| missing())?;
    let newest = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            copy_number(&file, &name).map(|n| (n, entry.path()))
        })
        .max_by_key(|(n, _)| *n)
        .map(|(_, path)| path)
        .ok_or_else(missing)?;
    put_back(&newest, &item.home)
}

/// Which copy `file` is of `name` in a test run's trash folder: 1 for the name itself, N for
/// "name N".
fn copy_number(file: &str, name: &str) -> Option<u32> {
    if file == name {
        return Some(1);
    }
    let n: u32 = file.strip_prefix(name)?.strip_prefix(' ')?.parse().ok()?;
    (n > 1).then_some(n)
}

/// Moves `from` to `to`, its folder made first, unless something is there.
fn put_back(from: &Path, to: &Path) -> Result<(), RestoreError> {
    if taken(to) {
        return Err(RestoreError::Occupied(to.to_path_buf()));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| RestoreError::Failed(e.to_string()))?;
    }
    std::fs::rename(from, to).map_err(|e| RestoreError::Failed(e.to_string()))
}

/// The trash entry for `wanted` among `listed` (each entry's original path and when it was
/// deleted): one from where it was, sent at its `since` or after, the newest of them, and not
/// one already `chosen` for another item.
pub(super) fn pick(listed: &[(PathBuf, i64)], wanted: &Trashed, chosen: &[usize]) -> Option<usize> {
    listed
        .iter()
        .enumerate()
        .filter(|(i, (original, deleted))| {
            !chosen.contains(i)
                && *deleted >= wanted.since - SLACK
                && wanted.origin.matches(original)
        })
        .max_by_key(|(_, (_, deleted))| *deleted)
        .map(|(i, _)| i)
}

#[cfg(not(target_os = "macos"))]
fn system_restore(items: &[Trashed]) -> Result<(), RestoreError> {
    let items = items.to_vec();
    // The trash starts COM on Windows, as deleting does: on a thread of its own.
    let outcome = super::on_own_thread(move || Ok(restore_listed(&items)));
    outcome.unwrap_or_else(|why| Err(RestoreError::Failed(why)))
}

#[cfg(not(target_os = "macos"))]
fn restore_listed(items: &[Trashed]) -> Result<(), RestoreError> {
    use trash::os_limited;
    let all = os_limited::list().map_err(|e| RestoreError::Failed(e.to_string()))?;
    let listed: Vec<(PathBuf, i64)> = all
        .iter()
        .map(|entry| (entry.original_path(), entry.time_deleted))
        .collect();
    let mut chosen = Vec::new();
    for item in items {
        let at =
            pick(&listed, item, &chosen).ok_or_else(|| RestoreError::Missing(item.home.clone()))?;
        chosen.push(at);
    }
    let found: Vec<trash::TrashItem> = chosen.iter().map(|&i| all[i].clone()).collect();
    let originals: Vec<PathBuf> = found.iter().map(trash::TrashItem::original_path).collect();
    os_limited::restore_all(found).map_err(|e| match e {
        trash::Error::RestoreCollision { path, .. } => RestoreError::Occupied(path),
        other => RestoreError::Failed(other.to_string()),
    })?;
    // Back where the trash had it; a profile still has to come out of its private folder.
    for (item, original) in items.iter().zip(&originals) {
        if !same(original, &item.home) {
            put_back(original, &item.home)?;
            if let Some(private) = original.parent() {
                let _ = std::fs::remove_dir(private);
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn system_restore(_: &[Trashed]) -> Result<(), RestoreError> {
    Err(RestoreError::Unsupported)
}

/// `path` with its folder resolved as the trash resolves it (links followed), when it exists.
fn canonical(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?.canonicalize().ok()?;
    Some(parent.join(path.file_name()?))
}

fn canonical_dir(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

/// Whether two paths name the same place: Windows's `\\?\` prefix and letter case don't count.
fn same(a: &Path, b: &Path) -> bool {
    fn plain(p: &Path) -> String {
        let s = p.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    }
    a == b || plain(a) == plain(b)
}

#[cfg(test)]
mod tests;
