//! The native build's log and how its failures read: copied from the game's `sunrise-native-build` (tests/test_launcher_copies.py).
use crate::i18n::{tr, trf};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::{path::PathBuf, sync::Arc};

/// The native build's folder, under the launcher's build folder.
pub(crate) fn root() -> PathBuf {
    crate::backend::build_dir().join("native")
}

/// The build's log, kept until the next build.
pub fn log_path() -> PathBuf {
    root().join("build.log")
}

/// Snapshot the exact attempt while its lease excludes another writer. Keep the final
/// 256 KiB if a very large build log would otherwise travel through the UI.
pub(crate) fn snapshot() -> Option<Arc<str>> {
    const LIMIT: u64 = 256 << 10;
    let mut file = fs::File::open(log_path()).ok()?;
    let skip = file.metadata().ok()?.len().saturating_sub(LIMIT);
    file.seek(SeekFrom::Start(skip)).ok()?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let text = crate::launcher_log::scrub(&String::from_utf8_lossy(&bytes));
    Some(if skip == 0 {
        Arc::from(text)
    } else {
        Arc::from(format!(
            "{}\n\n{text}",
            tr("Earlier build output was omitted.")
        ))
    })
}

/// Makes the build log fresh for a new attempt; the error says why it couldn't, for the Build log page.
pub fn clear_log() -> Result<(), String> {
    fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    fs::write(log_path(), "").map_err(|e| format!("{}: {e}", log_path().display()))
}

/// The build before the last one's log: [`rotate_log`] moves the last build's here before a new
/// one starts, so a failure can be compared with the attempt before it. (The launcher's own: the
/// game's builder keeps one log.)
pub fn previous_log_path() -> PathBuf {
    root().join("build.log.1")
}

/// Keeps the last build's log as [`previous_log_path`] before [`clear_log`] starts a new one.
pub(crate) fn rotate_log() -> Result<(), String> {
    fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    rotate_in(&root())
}

/// Moves `dir`'s `build.log` over `build.log.1` when it holds anything; an empty log (a build that
/// stopped before writing) leaves the previous one as it is.
fn rotate_in(dir: &std::path::Path) -> Result<(), String> {
    let log = dir.join("build.log");
    match fs::metadata(&log) {
        Ok(meta) if meta.len() > 0 => {
            let previous = dir.join("build.log.1");
            fs::rename(&log, &previous).map_err(|e| format!("{}: {e}", previous.display()))
        }
        _ => Ok(()),
    }
}

/// Appends `message` (with a newline) to the build log, so a failure before any command is recorded.
pub fn append_log(message: &str) -> Result<(), String> {
    fs::create_dir_all(root()).map_err(|e| format!("{}: {e}", root().display()))?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
        .map_err(|e| format!("{}: {e}", log_path().display()))?;
    writeln!(log, "{message}").map_err(|e| e.to_string())
}

/// Appends scrubbed `message` to the build log while keeping [`append_log`] identical to the game's copy.
pub(crate) fn append_scrubbed(message: &str) -> Result<(), String> {
    append_log(&crate::launcher_log::scrub(message))
}

/// Appends `text` to the build log, the way a compiler warning reads.
pub fn log_warning(text: &str) {
    if let Ok(mut log) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let line = crate::launcher_log::scrub(&trf("warning: {text}", &[("text", text)]));
        let _ = writeln!(log, "{line}");
    }
}

/// What a cancelled build fails with: the card shows no error for it.
pub const CANCELLED: &str = "Build cancelled";

/// A failed step's error: the `errors` lines not already among the last ones (`tail`), then those.
pub fn failure(what: &str, status: &str, errors: &[String], tail: &[String]) -> String {
    let end = diagnostic(&tail.join("\n")).unwrap_or_else(|| tail.join("\n"));
    let first: Vec<&str> = errors
        .iter()
        .filter(|e| !tail.contains(e))
        .map(String::as_str)
        .collect();
    let (shown, first) = if first.is_empty() {
        (tr("The end of its output"), String::new())
    } else {
        (
            tr("Its first errors and the end of its output"),
            format!("{}\n…\n", first.join("\n")),
        )
    };
    let whole = trf(
        "{shown}, the whole of it in {log}",
        &[("shown", shown), ("log", &log_path().display().to_string())],
    );
    format!("{} ({status}). {whole}:\n{first}{end}", failed(what))
}

/// How [`failure`] starts for `what`, which is how a failure is traced to a mod.
pub fn failed(what: &str) -> String {
    trf("{what} failed", &[("what", what)])
}

/// Extracts the mod id from a mixin manifest or mod file path (e.g. `.../mixins.incoming/<mod_id>/...`).
fn mod_id_from_file(file: &str) -> Option<&str> {
    for prefix in ["mixins.incoming", "mods.incoming"] {
        if let Some(pos) = file.find(prefix) {
            let rest = &file[pos + prefix.len()..];
            let sub = rest.trim_start_matches(['/', '\\']);
            if let Some(end) = sub.find(['/', '\\']) {
                let id = &sub[..end];
                if !id.is_empty() {
                    return Some(id);
                }
            }
        }
    }
    None
}

/// A horizon-mixins diagnostic (`{"code", "message", "file"}`) in one line, led by the mod it names.
fn diagnostic(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let value: serde_json::Value = serde_json::from_str(&text[start..]).ok()?;
    let mod_id = value["mod_id"]
        .as_str()
        .or_else(|| value["file"].as_str().and_then(mod_id_from_file));
    let culprit = match (mod_id, value["injection_id"].as_str()) {
        (Some(m), Some(i)) => format!("{m} ({i}): "),
        (Some(m), None) => format!("{m}: "),
        _ => String::new(),
    };
    let mut line = format!(
        "{culprit}{}: {}",
        value["code"].as_str()?,
        value["message"].as_str()?
    );
    if let Some(file) = value["file"].as_str() {
        line += &format!(" ({file})");
    }
    Some(line)
}

/// What the build log and a failure call compiling mod `id`.
pub fn compiling(id: &str) -> String {
    trf("Compiling {mod}", &[("mod", id)])
}

/// Why a build can't use the prebuilt game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A mod declares Cargo features, or asks the mod API for features of its own.
    Features { mod_id: String },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Features { mod_id } => trf(
                "E_NATIVE_FEATURES: {mod} requests Cargo features; use the pinned SDK feature set",
                &[("mod", mod_id)],
            ),
        };
        f.write_str(&text)
    }
}

impl Refusal {
    /// What the player reads about it, in the words of a mod that doesn't compile: the code and
    /// its remedy for the mod's author stay in the build log ([`Display`](std::fmt::Display)).
    pub fn plain(&self) -> String {
        let why = match self {
            Self::Features { mod_id } => trf(
                "{mod} can't be built here: it asks for build options Sunrise's game doesn't offer.",
                &[("mod", mod_id)],
            ),
        };
        format!(
            "{why} {}",
            tr(
                "The problem is in the mod, not in your game. Switch it off to play, or send the log to its author."
            )
        )
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::rotate_in;
    use std::fs;

    /// A new build keeps the last one's log as build.log.1; an empty log never replaces it.
    #[test]
    fn a_new_build_keeps_the_last_log_as_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let (log, previous) = (dir.path().join("build.log"), dir.path().join("build.log.1"));
        rotate_in(dir.path()).unwrap();
        assert!(!previous.exists());
        fs::write(&log, "first build\n").unwrap();
        rotate_in(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(&previous).unwrap(), "first build\n");
        assert!(!log.exists());
        fs::write(&log, "").unwrap();
        rotate_in(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(&previous).unwrap(), "first build\n");
        fs::write(&log, "second build\n").unwrap();
        rotate_in(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(&previous).unwrap(), "second build\n");
    }
}
