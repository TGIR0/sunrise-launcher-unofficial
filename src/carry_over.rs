//! Opt-in import of a player's data from an earlier Horizon launcher (`identity::EARLIER`).
//!
//! Nothing is copied automatically at startup: startup only cleans up any partial `.carry-over`
//! staging folder left by an older launcher without finishing it. After the window opens, a
//! background worker checks whether Horizon data exists, measures what would come over, and
//! imports it only if the player accepts. Horizon's own folders are only read, and existing
//! Sunrise files are never overwritten.
use crate::data_location::{self, Roots};
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What a launcher folder holds that is the player's: settings, accounts (with the secrets file
/// of a computer without a keychain), the instances' names and icons, and servers. Game builds,
/// downloads, caches and logs are made again.
const LAUNCHER_STATE: [&str; 7] = [
    crate::paths::SETTINGS,
    "accounts.json",
    crate::account::SECRETS_FILE,
    "account-secrets.key",
    "instances.json",
    "servers.json",
    "servers",
];

/// What a game folder holds that the game makes again: its content cache, compiled scripts and
/// downloads. Not copied: a Horizon game folder's `.horizon-cache` is most of its files and
/// contains links into the earlier launcher's builds.
const GAME_CACHES: [&str; 4] = [".horizon-cache", ".sunrise-cache", "wasm-cache", "cache"];

/// Entries an earlier failed start left in a launcher folder; anything else is player data.
const LEFT_BY_A_FAILED_START: [&str; 2] = [".instances.lock", "cache"];

/// Where an older launcher moved a failed-start launcher folder while publishing a carry-over.
const LEFTOVER: &str = ".carry-over-leftover";

/// Optional override for manual testing and screenshot captures in a scratch environment.
const HORIZON_DATA_ENV: &str = "SUNRISE_HORIZON_DATA_DIR";

/// Cancellation token shared between the UI and the Horizon import worker.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Which phase an accepted Horizon import is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Scanning,
    Copying,
    Finishing,
}

/// Live progress reported by [`import_into`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// Summary of Horizon data found on disk, computed off the UI thread before offering import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub source: Roots,
    pub total_bytes: u64,
    pub file_count: u64,
    pub has_worlds: bool,
    pub has_packs: bool,
    pub has_mods: bool,
    pub has_settings: bool,
}

/// Result of a completed Horizon import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub files_copied: u64,
    pub bytes_copied: u64,
}

/// Typed failure for Horizon import detection and execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    Cancelled,
    NothingToImport,
    Failed(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str(crate::i18n::tr("Import cancelled.")),
            Self::NothingToImport => {
                f.write_str(crate::i18n::tr("No Horizon data found to import."))
            }
            Self::Failed(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for ImportError {}

/// Cleans up any partial `.carry-over` staging directory, lock file, or empty failed-start
/// leftover beside `launcher` without finishing an interrupted carry-over.
/// Never reads, scans, or copies Horizon's folders.
pub fn cleanup_partial_in(launcher: &Path) {
    let stage = launcher.with_file_name(".carry-over");
    if is_real_dir(&stage) {
        match fs::remove_dir_all(&stage) {
            Ok(()) => crate::launcher_log::line("Removed leftover .carry-over staging folder."),
            Err(error) => crate::launcher_log::line(format!(
                "Could not remove leftover .carry-over folder: {}",
                crate::launcher_log::safe_error(&error.to_string())
            )),
        }
    }
    let lock = launcher.with_file_name(".carry-over.lock");
    if is_real_file(&lock) {
        let _ = fs::remove_file(&lock);
    }
    let leftover = launcher.with_file_name(LEFTOVER);
    if is_real_dir(&leftover) && matches!(launcher_in_use(&leftover), Ok(false)) {
        let _ = fs::remove_dir_all(&leftover);
    }
}

/// Detects Horizon data for the current environment and computes its preview off the UI thread.
/// Returns `None` when no Horizon data is present or when scratch home overrides are active
/// without `SUNRISE_HORIZON_DATA_DIR`.
pub fn detect_preview() -> Option<Preview> {
    let (data, config) = default_search_roots()?;
    detect_preview_in(&data, &config).ok().flatten()
}

/// Detects Horizon data under `data` / `config` and computes its [`Preview`].
pub fn detect_preview_in(data: &Path, config: &Path) -> Result<Option<Preview>, ImportError> {
    let Some(source) = find_earlier_roots(data, config)? else {
        return Ok(None);
    };
    preview_roots(&source)
}

/// Computes what would be copied from `source` (worlds, packs, mods, settings) and its total size.
pub fn preview_roots(source: &Roots) -> Result<Option<Preview>, ImportError> {
    let mut summary = Preview {
        source: source.clone(),
        total_bytes: 0,
        file_count: 0,
        has_worlds: false,
        has_packs: false,
        has_mods: false,
        has_settings: false,
    };
    for name in LAUNCHER_STATE {
        let path = source.launcher.join(name);
        let (files, bytes) = measure_tree(&path, &[])?;
        if files > 0 {
            summary.file_count += files;
            summary.total_bytes += bytes;
            summary.has_settings = true;
        }
    }
    if is_real_dir(&source.game) {
        let entries = fs::read_dir(&source.game)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", source.game.display())))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            if GAME_CACHES.iter().any(|skip| name == *skip) {
                continue;
            }
            let path = entry.path();
            let (files, bytes) = measure_tree(&path, &[])?;
            if files == 0 {
                continue;
            }
            summary.file_count += files;
            summary.total_bytes += bytes;
            classify_game_entry(&name.to_string_lossy(), &path, &mut summary);
        }
    }
    Ok((summary.file_count > 0).then_some(summary))
}

/// Imports Horizon data from `source` into `target` through a transient staging directory beside
/// `target.launcher`. Cancelling stops copying and deletes the staging directory without changing
/// either `source` or `target`. Existing files in `target` are never overwritten.
pub fn import_into(
    source: &Roots,
    target: &Roots,
    cancel: &Cancel,
    mut progress: impl FnMut(Progress),
) -> Result<Outcome, ImportError> {
    if cancel.is_cancelled() {
        return Err(ImportError::Cancelled);
    }
    progress(Progress {
        step: Step::Scanning,
        files_done: 0,
        files_total: 0,
        bytes_done: 0,
        bytes_total: 0,
    });
    let preview = preview_roots(source)?.ok_or(ImportError::NothingToImport)?;
    if cancel.is_cancelled() {
        return Err(ImportError::Cancelled);
    }
    let stage_parent = target
        .launcher
        .parent()
        .unwrap_or(target.launcher.as_path());
    fs::create_dir_all(stage_parent)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", stage_parent.display())))?;
    let stage = tempfile::Builder::new()
        .prefix(".horizon-import-")
        .tempdir_in(stage_parent)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", stage_parent.display())))?;
    let staged = Roots {
        launcher: stage.path().join("launcher"),
        game: stage.path().join("game"),
        build: stage.path().join("launcher"),
    };
    fs::create_dir_all(&staged.launcher)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", staged.launcher.display())))?;
    fs::create_dir_all(&staged.game)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", staged.game.display())))?;

    let mut state = CopyState {
        progress: Progress {
            step: Step::Copying,
            files_done: 0,
            files_total: preview.file_count,
            bytes_done: 0,
            bytes_total: preview.total_bytes,
        },
        cancel,
        report: &mut progress,
    };
    (state.report)(state.progress.clone());

    for name in LAUNCHER_STATE {
        let from = source.launcher.join(name);
        if from.exists() {
            copy_cancellable(&from, &staged.launcher.join(name), &[], &mut state)?;
        }
    }
    if is_real_dir(&source.game) {
        copy_cancellable(&source.game, &staged.game, &GAME_CACHES, &mut state)?;
    }
    if state.cancel.is_cancelled() {
        return Err(ImportError::Cancelled);
    }
    crate::relocation::prepare_paths(&staged, source, target).map_err(ImportError::Failed)?;
    if state.cancel.is_cancelled() {
        return Err(ImportError::Cancelled);
    }

    let files_copied = state.progress.files_done;
    let bytes_copied = state.progress.bytes_done;
    (state.report)(Progress {
        step: Step::Finishing,
        files_done: files_copied,
        files_total: preview.file_count,
        bytes_done: bytes_copied,
        bytes_total: preview.total_bytes,
    });
    merge_tree(&staged.game, &target.game)?;
    merge_launcher_state(&staged.launcher, &target.launcher)?;
    Ok(Outcome {
        files_copied,
        bytes_copied,
    })
}

struct CopyState<'a, F> {
    progress: Progress,
    cancel: &'a Cancel,
    report: &'a mut F,
}

fn copy_cancellable<F: FnMut(Progress)>(
    source: &Path,
    dest: &Path,
    skip: &[&str],
    state: &mut CopyState<'_, F>,
) -> Result<(), ImportError> {
    if state.cancel.is_cancelled() {
        return Err(ImportError::Cancelled);
    }
    let meta = match fs::symlink_metadata(source) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(ImportError::Failed(format!("{}: {e}", source.display()))),
    };
    if crate::native_cache::linked(&meta) {
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dest)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", dest.display())))?;
        let entries = fs::read_dir(source)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", source.display())))?;
        for entry in entries {
            if state.cancel.is_cancelled() {
                return Err(ImportError::Cancelled);
            }
            let entry =
                entry.map_err(|e| ImportError::Failed(format!("{}: {e}", source.display())))?;
            if skip.iter().any(|name| entry.file_name() == *name) {
                continue;
            }
            copy_cancellable(&entry.path(), &dest.join(entry.file_name()), &[], state)?;
        }
    } else if meta.is_file() {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| ImportError::Failed(format!("{}: {e}", parent.display())))?;
        }
        copy_file_cancellable(source, dest, &meta, state)?;
    }
    Ok(())
}

fn copy_file_cancellable<F: FnMut(Progress)>(
    source: &Path,
    dest: &Path,
    meta: &fs::Metadata,
    state: &mut CopyState<'_, F>,
) -> Result<(), ImportError> {
    let mut input = File::open(source)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", source.display())))?;
    let mut output =
        File::create(dest).map_err(|e| ImportError::Failed(format!("{}: {e}", dest.display())))?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        if state.cancel.is_cancelled() {
            return Err(ImportError::Cancelled);
        }
        let n = input
            .read(&mut buf)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", source.display())))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buf[..n])
            .map_err(|e| ImportError::Failed(format!("{}: {e}", dest.display())))?;
        state.progress.bytes_done = state.progress.bytes_done.saturating_add(n as u64);
    }
    let _ = fs::set_permissions(dest, meta.permissions());
    state.progress.files_done += 1;
    (state.report)(state.progress.clone());
    Ok(())
}

/// Non-destructively merges `staged` into `target`: existing files in `target` stay untouched.
fn merge_tree(staged: &Path, target: &Path) -> Result<(), ImportError> {
    if !staged.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(target)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", target.display())))?;
    for entry in fs::read_dir(staged)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", staged.display())))?
    {
        let entry = entry.map_err(|e| ImportError::Failed(format!("{}: {e}", staged.display())))?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if from.is_dir() {
            if !to.exists() {
                move_entry(&from, &to)?;
            } else if to.is_dir() {
                merge_tree(&from, &to)?;
            }
        } else if !to.exists() {
            move_entry(&from, &to)?;
        }
    }
    Ok(())
}

/// Merges staged launcher state into `target`: structured JSON files (`instances.json`,
/// `servers.json`, `settings.json`) are merged at the data level so existing Sunrise entries
/// stay intact while Horizon's profiles, servers and unset settings come over, and
/// `horizon_import_prompted = true` is persisted atomically.
fn merge_launcher_state(staged: &Path, target: &Path) -> Result<(), ImportError> {
    merge_instances_json(
        &staged.join("instances.json"),
        &target.join("instances.json"),
    )?;
    merge_servers_json(&staged.join("servers.json"), &target.join("servers.json"))?;
    merge_settings_json(
        &staged.join(crate::paths::SETTINGS),
        &target.join(crate::paths::SETTINGS),
    )?;
    merge_tree(staged, target)?;
    Ok(())
}

fn read_json_file(path: &Path) -> Option<serde_json::Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic(
    path: &Path,
    value: &serde_json::Value,
    private: bool,
) -> Result<(), ImportError> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", parent.display())))?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| ImportError::Failed(e.to_string()))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".horizon-merge-")
        .tempfile_in(parent)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", parent.display())))?;
    #[cfg(unix)]
    if private {
        let _ = temp
            .as_file()
            .set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = private;
    temp.write_all(&bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?;
    temp.persist(path)
        .map_err(|e| ImportError::Failed(format!("{}: {}", path.display(), e.error)))?;
    Ok(())
}

/// Merges Horizon's `instances.json` into an existing Sunrise `instances.json` by instance id.
fn merge_instances_json(staged: &Path, target: &Path) -> Result<(), ImportError> {
    if !staged.is_file() || !target.is_file() {
        return Ok(());
    }
    let (Some(mut dst), Some(src)) = (read_json_file(target), read_json_file(staged)) else {
        return Ok(());
    };
    let (Some(dst_obj), Some(src_obj)) = (dst.as_object_mut(), src.as_object()) else {
        return Ok(());
    };
    if let Some(src_instances) = src_obj
        .get("instances")
        .and_then(serde_json::Value::as_object)
    {
        let dst_instances = dst_obj
            .entry("instances".to_string())
            .or_insert_with(|| serde_json::json!({}));
        if let Some(map) = dst_instances.as_object_mut() {
            for (id, meta) in src_instances {
                map.entry(id.clone()).or_insert_with(|| meta.clone());
            }
        }
    }
    for (key, value) in src_obj {
        if key != "instances" {
            dst_obj.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    write_json_atomic(target, &dst, false)
}

/// Appends non-duplicate server entries from Horizon's `servers.json` into Sunrise's.
fn merge_servers_json(staged: &Path, target: &Path) -> Result<(), ImportError> {
    if !staged.is_file() || !target.is_file() {
        return Ok(());
    }
    let (Some(mut dst), Some(src)) = (read_json_file(target), read_json_file(staged)) else {
        return Ok(());
    };
    let (Some(dst_entries), Some(src_entries)) = (dst.as_array_mut(), src.as_array()) else {
        return Ok(());
    };
    for entry in src_entries {
        let duplicate = dst_entries.iter().any(|existing| {
            if entry.get("dir").is_some() {
                existing.get("host") == entry.get("host") && existing.get("dir") == entry.get("dir")
            } else {
                existing == entry
            }
        });
        if !duplicate {
            dst_entries.push(entry.clone());
        }
    }
    write_json_atomic(target, &dst, false)
}

/// Copies unset keys from Horizon's `settings.json` into Sunrise's and persists
/// `horizon_import_prompted = true` atomically.
fn merge_settings_json(staged: &Path, target: &Path) -> Result<(), ImportError> {
    let mut dst = read_json_file(target)
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(src_obj) = read_json_file(staged)
        .as_ref()
        .and_then(serde_json::Value::as_object)
    {
        if let Some(dst_obj) = dst.as_object_mut() {
            for (key, value) in src_obj {
                if key == "horizon_import_prompted" || value.is_null() {
                    continue;
                }
                if dst_obj.get(key).is_none_or(serde_json::Value::is_null) {
                    dst_obj.insert(key.clone(), value.clone());
                }
            }
        }
    }
    if let Some(dst_obj) = dst.as_object_mut() {
        dst_obj.insert(
            "horizon_import_prompted".into(),
            serde_json::Value::Bool(true),
        );
    }
    write_json_atomic(target, &dst, true)
}

fn move_entry(from: &Path, to: &Path) -> Result<(), ImportError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| ImportError::Failed(format!("{}: {e}", parent.display())))?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        merge_tree(from, to)
    } else {
        fs::copy(from, to).map_err(|e| ImportError::Failed(format!("{}: {e}", to.display())))?;
        let _ = fs::remove_file(from);
        Ok(())
    }
}

/// The folders of the earlier Horizon launcher on this computer, if there are any: where its
/// profiles can be imported from one by one (`instances::import_launchers`).
pub fn horizon_roots() -> Option<Roots> {
    let (data, config) = default_search_roots()?;
    find_earlier_roots(&data, &config).ok().flatten()
}

fn default_search_roots() -> Option<(PathBuf, PathBuf)> {
    if let Some(dir) = std::env::var_os(HORIZON_DATA_ENV).filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(dir);
        return Some((dir.clone(), dir));
    }
    let overridden = ["SUNRISE_LAUNCHER_HOME", "SUNRISE_HOME"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
    if crate::identity::EARLIER.is_empty() || overridden {
        return None;
    }
    Some((dirs::data_dir()?, dirs::config_dir()?))
}

fn classify_game_entry(name: &str, path: &Path, summary: &mut Preview) {
    match name {
        "saves" => summary.has_worlds = true,
        "resourcepacks" | "shaderpacks" | "datapacks" | "sunrise-packs" | "horizon-packs"
        | "ports" => summary.has_packs = true,
        "mods"
        | "sunrise-mods"
        | "horizon-mods"
        | "sunrise-native-mods"
        | "horizon-native-mods"
        | "sunrise-mods.txt"
        | "horizon-mods.txt" => summary.has_mods = true,
        "options.txt" => summary.has_settings = true,
        "instances" => classify_instances(path, summary),
        _ => {}
    }
}

fn classify_instances(instances_dir: &Path, summary: &mut Preview) {
    let Ok(entries) = fs::read_dir(instances_dir) else {
        return;
    };
    for inst in entries.flatten() {
        let Ok(children) = fs::read_dir(inst.path()) else {
            continue;
        };
        for child in children.flatten() {
            let name = child.file_name();
            if name != "instances" {
                classify_game_entry(&name.to_string_lossy(), &child.path(), summary);
            }
        }
    }
}

fn measure_tree(path: &Path, skip: &[&str]) -> Result<(u64, u64), ImportError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((0, 0)),
        Err(e) => return Err(ImportError::Failed(format!("{}: {e}", path.display()))),
    };
    if crate::native_cache::linked(&meta) {
        return Ok((0, 0));
    }
    if meta.is_file() {
        return Ok((1, meta.len()));
    }
    if !meta.is_dir() {
        return Ok((0, 0));
    }
    let mut files = 0u64;
    let mut bytes = 0u64;
    for entry in
        fs::read_dir(path).map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?
    {
        let entry = entry.map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?;
        if skip.iter().any(|name| entry.file_name() == *name) {
            continue;
        }
        let (f, b) = measure_tree(&entry.path(), &[])?;
        files += f;
        bytes += b;
    }
    Ok((files, bytes))
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_dir() && !crate::native_cache::linked(&meta))
}

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && !crate::native_cache::linked(&meta))
}

/// Whether `launcher` holds anything besides failed-start leftovers or logs.
fn launcher_in_use(launcher: &Path) -> Result<bool, ImportError> {
    match fs::symlink_metadata(launcher) {
        Ok(meta) if crate::native_cache::linked(&meta) || !meta.is_dir() => return Ok(true),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(ImportError::Failed(format!("{}: {e}", launcher.display()))),
    }
    for entry in fs::read_dir(launcher)
        .map_err(|e| ImportError::Failed(format!("{}: {e}", launcher.display())))?
    {
        let entry =
            entry.map_err(|e| ImportError::Failed(format!("{}: {e}", launcher.display())))?;
        let name = entry.file_name();
        if name == "logs" {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?;
            if !meta.is_dir() || crate::native_cache::linked(&meta) {
                return Ok(true);
            }
            for log in fs::read_dir(&path)
                .map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?
            {
                let log =
                    log.map_err(|e| ImportError::Failed(format!("{}: {e}", path.display())))?;
                let meta = fs::symlink_metadata(log.path())
                    .map_err(|e| ImportError::Failed(format!("{}: {e}", log.path().display())))?;
                if !meta.is_file()
                    || crate::native_cache::linked(&meta)
                    || !crate::launcher_log::is_rotation_file(&log.file_name())
                {
                    return Ok(true);
                }
            }
        } else if !LEFT_BY_A_FAILED_START
            .iter()
            .any(|allowed| name == *allowed)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn find_earlier_roots(data: &Path, config: &Path) -> Result<Option<Roots>, ImportError> {
    for &(old_launcher, old_game, location) in crate::identity::EARLIER {
        if let Some(roots) = earlier_roots(data, config, old_launcher, old_game, location)? {
            return Ok(Some(roots));
        }
    }
    Ok(None)
}

fn earlier_roots(
    data: &Path,
    config: &Path,
    launcher: &str,
    game: &str,
    location: &str,
) -> Result<Option<Roots>, ImportError> {
    let moved = data_location::resolve_at(&config.join(location).join(crate::paths::LOCATION))
        .map_err(ImportError::Failed)?;
    let roots = moved.unwrap_or_else(|| Roots {
        launcher: data.join(launcher),
        game: data.join(game),
        build: data.join(launcher),
    });
    Ok((roots.launcher.is_dir() || roots.game.is_dir()).then_some(roots))
}

#[cfg(test)]
mod tests;
