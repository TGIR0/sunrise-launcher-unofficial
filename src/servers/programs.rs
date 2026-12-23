//! The servers' programs: an installed Sunrise version, laid out as install.sh lays it out.

use super::*;

const GAME_VERSION_FILE: &str = ".sunrise-game-version";

pub fn runtime_root() -> PathBuf {
    backend::data_dir().join("server-runtime")
}

/// `sunrise-server` of the release in use, once one is set up.
pub fn program() -> Option<PathBuf> {
    Some(runtime_root().join("current").join(PROGRAM)).filter(|p| p.is_file())
}

/// The release the servers run.
pub fn runtime_release() -> Option<String> {
    let target = fs::canonicalize(runtime_root().join("current")).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

/// Where `sunrise-server` finds the game files: the folder install.sh keeps across updates.
pub fn game_files(root: &Path, game_version: &str) -> PathBuf {
    root.join("game-files/sunrise-client").join(game_version)
}

/// Whether the servers' game files are there.
pub fn game_files_ready() -> bool {
    let root = runtime_root();
    // The current release carries the lock it was built with, even after the
    // launcher installation it came from has been removed.
    backend::hosting_game_version(&root.join("current")).is_ok_and(|game_version| {
        game_files(&root, &game_version)
            .join("sunrise-resources.json")
            .is_file()
    })
}

/// Whether an installed version can host: it ships `sunrise-server` and is prepared.
pub fn can_host(tag: &str) -> Result<(), String> {
    host_resources(tag).map(|_| ()).map_err(String::from)
}

/// Why the servers' programs couldn't be set up. Only [`SetUpError::NotPrepared`] is answered
/// with Prepare; every other reason (a prepare already running, a file that couldn't be copied)
/// is only said.
#[derive(Debug, PartialEq)]
pub enum SetUpError {
    /// The version's game files aren't prepared yet.
    NotPrepared(String),
    Other(String),
}

impl std::fmt::Display for SetUpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPrepared(message) | Self::Other(message) => f.write_str(message),
        }
    }
}

impl From<String> for SetUpError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<SetUpError> for String {
    fn from(error: SetUpError) -> Self {
        error.to_string()
    }
}

struct HostResources {
    owner: String,
    base: PathBuf,
    game_version: String,
    folder: PathBuf,
}

pub fn has_server_program(tag: &str) -> bool {
    backend::version_dir(tag).join(PROGRAM).is_file()
}

fn host_resources(tag: &str) -> Result<HostResources, SetUpError> {
    if !has_server_program(tag) {
        return Err(SetUpError::Other(trf(
            "Sunrise {tag} has no server program. Install a newer game build first.",
            &[("tag", tag)],
        )));
    }
    let (owner, base) = backend::installed_resources_root(tag)?;
    let game_version = backend::hosting_game_version(&base)?;
    let folder = backend::resources_for_game(&base, &game_version);
    if !backend::prepared_at(&folder) {
        return Err(SetUpError::NotPrepared(trf(
            "Sunrise {tag} isn't prepared yet: press Prepare on the Play page (it uses your own Minecraft {version})",
            &[("tag", tag), ("version", game_version.as_str())],
        )));
    }
    Ok(HostResources {
        owner,
        base,
        game_version,
        folder,
    })
}

/// Sets up the servers' programs from the installed version `tag` (if none are yet) and copies its
/// prepared game files for them. Safe to run again: it only refreshes the game files.
pub fn set_up(tag: &str) -> Result<(), SetUpError> {
    let resources = host_resources(tag)?;
    // Keep the base's prepared files stable while completing reports and copying them.
    let _preparation = backend::prepare_lock_at(&resources.base, &resources.owner)?;
    backend::complete_reports_at(
        &backend::versions_dir(),
        &resources.owner,
        &resources.base,
        &resources.folder,
    );
    set_up_in(
        &runtime_root(),
        &backend::version_dir(tag),
        tag,
        &resources.game_version,
        &resources.folder,
    )
    .map_err(SetUpError::Other)
}

/// Per-Minecraft-version runtime link path, rejecting unsafe path segments.
fn current_for_version(root: &Path, game_version: &str) -> Option<PathBuf> {
    let name = crate::browser::safe_name(game_version)?;
    Some(root.join(format!("current-{name}")))
}

fn legacy_current_for(root: &Path, game_version: &str) -> Option<PathBuf> {
    let legacy = root.join("current");
    (legacy.exists()
        && backend::hosting_game_version(&legacy).ok().as_deref() == Some(game_version))
    .then_some(legacy)
}

fn ready_game_files(root: &Path, game_version: &str) -> Option<PathBuf> {
    current_for_version(root, game_version)?;
    let dir = game_files(root, game_version);
    dir.join("sunrise-resources.json").is_file().then_some(dir)
}

fn compare_game_dir(a: &str, b: &str) -> std::cmp::Ordering {
    match (
        crate::instances::GameLine::parse(a),
        crate::instances::GameLine::parse(b),
    ) {
        (Some(la), Some(lb)) => la.cmp(&lb),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => a.cmp(b),
    }
}

/// The Minecraft version that an installed Sunrise build targets.
pub fn tag_game_version(tag: &str) -> Result<String, SetUpError> {
    let (_, base) = backend::installed_resources_root(tag)?;
    backend::hosting_game_version(&base).map_err(SetUpError::from)
}

pub(super) fn check_host_resources(tag: &str) -> Result<(), SetUpError> {
    host_resources(tag).map(|_| ())
}

pub fn write_server_game_version(dir: &Path, game_version: &str) -> std::io::Result<()> {
    let valid = crate::browser::safe_name(game_version.trim()).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Invalid Minecraft version: {game_version}"),
        )
    })?;
    fs::write(dir.join(GAME_VERSION_FILE), valid)
}

pub fn server_game_version(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join(GAME_VERSION_FILE)).ok()?;
    crate::browser::safe_name(text.trim()).map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ResolvedRuntime {
    pub(super) program: PathBuf,
    pub(super) release_link: PathBuf,
}

fn release_link_for_in(root: &Path, game_version: &str) -> Option<PathBuf> {
    let version_current = current_for_version(root, game_version)?;
    if version_current.join(PROGRAM).is_file() {
        return Some(version_current);
    }
    let legacy = legacy_current_for(root, game_version)?;
    legacy.join(PROGRAM).is_file().then_some(legacy)
}

pub(super) fn runtime_for_dir(dir: &Path) -> Option<ResolvedRuntime> {
    runtime_for_dir_in(&runtime_root(), dir)
}

pub(super) fn runtime_for_dir_in(root: &Path, dir: &Path) -> Option<ResolvedRuntime> {
    let release_link = match fs::read_to_string(dir.join(GAME_VERSION_FILE)) {
        Ok(text) => release_link_for_in(root, crate::browser::safe_name(text.trim())?)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let legacy = root.join("current");
            legacy.join(PROGRAM).is_file().then_some(legacy)?
        }
        Err(_) => return None,
    };
    Some(ResolvedRuntime {
        program: release_link.join(PROGRAM),
        release_link,
    })
}

/// `sunrise-server` for `game_version`, falling back to legacy `current` when it matches.
pub fn program_for(game_version: &str) -> Option<PathBuf> {
    program_for_in(&runtime_root(), game_version)
}

pub(super) fn program_for_in(root: &Path, game_version: &str) -> Option<PathBuf> {
    Some(release_link_for_in(root, game_version)?.join(PROGRAM))
}

/// The release folder name serving `game_version`, falling back to legacy `current`.
pub fn runtime_release_for(game_version: &str) -> Option<String> {
    runtime_release_for_in(&runtime_root(), game_version)
}

pub(super) fn runtime_release_for_in(root: &Path, game_version: &str) -> Option<String> {
    let version_current = current_for_version(root, game_version)?;
    let target = fs::canonicalize(&version_current)
        .ok()
        .or_else(|| fs::canonicalize(legacy_current_for(root, game_version)?).ok())?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

/// Whether `game_version` has both a server binary and prepared game files.
pub fn game_files_ready_for(game_version: &str) -> bool {
    game_files_ready_for_in(&runtime_root(), game_version)
}

pub(super) fn game_files_ready_for_in(root: &Path, game_version: &str) -> bool {
    program_for_in(root, game_version).is_some() && ready_game_files(root, game_version).is_some()
}

/// Ready game files for `preferred_version`, else legacy `current`, else newest ready line.
pub fn runtime_game_files(preferred_version: Option<&str>) -> Option<PathBuf> {
    runtime_game_files_in(&runtime_root(), preferred_version)
}

pub(super) fn runtime_game_files_in(
    root: &Path,
    preferred_version: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = preferred_version.and_then(|v| ready_game_files(root, v)) {
        return Some(dir);
    }
    let legacy = root.join("current");
    if legacy.exists() {
        if let Ok(active) = backend::hosting_game_version(&legacy) {
            if let Some(dir) = ready_game_files(root, &active) {
                return Some(dir);
            }
        }
    }
    let entries = fs::read_dir(root.join("game-files/sunrise-client")).ok()?;
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let dir = ready_game_files(root, &name)?;
            Some((name, dir))
        })
        .max_by(|(a, _), (b, _)| compare_game_dir(a, b))
        .map(|(_, dir)| dir)
}

/// Copies a release with its already validated version and prepared resource folder.
pub(super) fn set_up_in(
    root: &Path,
    version: &Path,
    tag: &str,
    game_version: &str,
    resources: &Path,
) -> Result<(), String> {
    let Some(version_current) = current_for_version(root, game_version) else {
        return Err(format!("Invalid Minecraft version: {game_version}"));
    };
    let releases = root.join("releases");
    fs::create_dir_all(&releases).map_err(|e| format!("{}: {e}", releases.display()))?;
    let release = copy_release_if_missing(&releases, version, tag).map_err(|e| {
        trf(
            "copying {tag}: {error}",
            &[("tag", tag), ("error", &e.to_string())],
        )
    })?;
    link_release_game_files(root, &release).map_err(|e| e.to_string())?;
    if !version_current.exists()
        || backend::hosting_game_version(&version_current)
            .ok()
            .as_deref()
            != Some(game_version)
    {
        point(&version_current, &release).map_err(|e| e.to_string())?;
    }
    // Keep the legacy default link on the first installed runtime so another version never clobbers it.
    let current = root.join("current");
    if !current.exists() {
        point(&current, &release).map_err(|e| e.to_string())?;
    }
    // The game files: a copy (preparing again rewrites files in place), swapped in whole.
    // Native builds share their base's prepared resources, as Play does; only the
    // programs above come from the selected build.
    let to = game_files(root, game_version);
    let fresh = to.with_file_name(format!(".{game_version}.copying"));
    let _ = fs::remove_dir_all(&fresh);
    copy_dir(resources, &fresh).map_err(|e| {
        format!(
            "copying the game files from {} to {}: {e}",
            resources.display(),
            fresh.display()
        )
    })?;
    let old = to.with_file_name(format!(".{game_version}.old"));
    swap_dir(&fresh, &to, &old).map_err(|e| e.to_string())
}

fn copy_release_if_missing(releases: &Path, version: &Path, tag: &str) -> std::io::Result<PathBuf> {
    let release = releases.join(tag);
    if !release.join(PROGRAM).is_file() {
        let scratch = releases.join(format!(".{tag}.copying"));
        let _ = fs::remove_dir_all(&scratch);
        copy_release(version, &scratch)?;
        let _ = fs::remove_dir_all(&release);
        fs::rename(&scratch, &release)?;
    }
    Ok(release)
}

fn link_release_game_files(root: &Path, release: &Path) -> std::io::Result<()> {
    let local = release.join(".local");
    fs::create_dir_all(&local)?;
    let link = local.join("sunrise-client");
    if link.symlink_metadata().is_err() {
        let target = root.join("game-files/sunrise-client");
        fs::create_dir_all(&target)?;
        point(&link, &target)?;
    }
    Ok(())
}

fn swap_dir(fresh: &Path, to: &Path, old: &Path) -> std::io::Result<()> {
    let _ = fs::remove_dir_all(old);
    if to.exists() {
        fs::rename(to, old)?;
    }
    fs::rename(fresh, to)?;
    let _ = fs::remove_dir_all(old);
    Ok(())
}

/// A release folder without the launcher's own files (its prepared copy, install marker and the
/// game's macOS app bundle).
fn copy_release(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".local"
            || name == ".installed"
            || name == ".preparing.lock"
            || name == "Sunrise.app"
        {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn staging_link_path(link: &Path) -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = link
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing link name"))?
        .to_string_lossy();
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let staged = format!(".{name}.switching.{}.{seq}", std::process::id());
    Ok(match link.parent() {
        Some(parent) => parent.join(staged),
        None => PathBuf::from(staged),
    })
}

/// Makes `link` point at the folder `target`, as install.sh (a symbolic link) and install.ps1 (a
/// junction, which needs no admin rights) do.
pub(super) fn point(link: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let fresh = staging_link_path(link)?;
        let _ = fs::remove_file(&fresh);
        std::os::unix::fs::symlink(target, &fresh)?;
        if let Err(err) = fs::rename(&fresh, link) {
            let _ = fs::remove_file(&fresh);
            return Err(err);
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = fs::remove_dir(link);
        crate::sources::junction(target, link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_up_isolates_runtimes_per_minecraft_version() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let rt = root.join("runtime");
        let make_build = |tag: &str, mc: &str| {
            let version = root.join("versions").join(tag);
            let resources = version.join(".local/sunrise-client").join(mc);
            fs::create_dir_all(&resources).unwrap();
            fs::write(version.join(PROGRAM), format!("server-{tag}")).unwrap();
            fs::write(
                version.join("research-lock.json"),
                json!({"minecraft": {"version": mc}}).to_string(),
            )
            .unwrap();
            fs::write(
                resources.join("sunrise-resources.json"),
                json!({"mc": mc}).to_string(),
            )
            .unwrap();
            (version, resources)
        };
        let (v1, r1) = make_build("v1", "26.3");
        let (v2, r2) = make_build("v2", "26.4");
        let (v3, r3) = make_build("v3", "26.4.1");
        set_up_in(&rt, &v1, "v1", "26.3", &r1).unwrap();
        set_up_in(&rt, &v2, "v2", "26.4", &r2).unwrap();
        set_up_in(&rt, &v3, "v3", "26.4.1", &r3).unwrap();

        for (mc, tag) in [("26.3", "v1"), ("26.4", "v2"), ("26.4.1", "v3")] {
            assert_eq!(
                fs::canonicalize(rt.join(format!("current-{mc}"))).unwrap(),
                fs::canonicalize(rt.join("releases").join(tag)).unwrap()
            );
            assert_eq!(
                fs::read_to_string(program_for_in(&rt, mc).unwrap()).unwrap(),
                format!("server-{tag}")
            );
            assert_eq!(runtime_release_for_in(&rt, mc).as_deref(), Some(tag));
            assert!(game_files_ready_for_in(&rt, mc));
        }
        assert_eq!(
            (program_for_in(&rt, "26.5"), program_for_in(&rt, "../26.3")),
            (None, None)
        );
        assert_eq!(runtime_release_for_in(&rt, "26.5"), None);
        assert!(!game_files_ready_for_in(&rt, "26.5"));
        assert!(set_up_in(&rt, &v1, "v1", "../26.3", &r1).is_err());
        assert!(set_up_in(&rt, &v1, "v1", "26.3/sub", &r1).is_err());
        assert!(set_up_in(&rt, &v1, "v1", "", &r1).is_err());

        // The legacy default stays on the first installed runtime and its files stay untouched.
        assert_eq!(
            fs::canonicalize(rt.join("current")).unwrap(),
            fs::canonicalize(rt.join("releases/v1")).unwrap()
        );
        assert_eq!(
            fs::read_to_string(game_files(&rt, "26.3").join("sunrise-resources.json")).unwrap(),
            r#"{"mc":"26.3"}"#
        );
        assert_eq!(
            runtime_game_files_in(&rt, Some("26.4")),
            Some(game_files(&rt, "26.4"))
        );
        assert_eq!(
            runtime_game_files_in(&rt, Some("26.4.1")),
            Some(game_files(&rt, "26.4.1"))
        );
        assert_eq!(
            runtime_game_files_in(&rt, Some("26.5")),
            Some(game_files(&rt, "26.3"))
        );
        assert_eq!(
            runtime_game_files_in(&rt, Some("../26.4")),
            Some(game_files(&rt, "26.3"))
        );

        let current = rt.join("current");
        #[cfg(unix)]
        fs::remove_file(&current).unwrap();
        #[cfg(windows)]
        fs::remove_dir(&current).unwrap();
        assert_eq!(
            runtime_game_files_in(&rt, None),
            Some(game_files(&rt, "26.4.1"))
        );
        assert_eq!(
            runtime_game_files_in(&rt, Some("26.5")),
            Some(game_files(&rt, "26.4.1"))
        );
        assert_eq!(runtime_release_for_in(&rt, "26.3").as_deref(), Some("v1"));
        assert_eq!(
            runtime_game_files_in(&root.join("empty-runtime"), None),
            None
        );
    }

    #[test]
    fn legacy_current_runtime_resolves_only_its_own_minecraft_version() {
        let scratch = tempfile::tempdir().unwrap();
        let rt = scratch.path().join("runtime");
        let release = rt.join("releases/legacy");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join(PROGRAM), "legacy-server").unwrap();
        point(&rt.join("current"), &release).unwrap();
        assert_eq!(
            fs::read_to_string(program_for_in(&rt, "26.3").unwrap()).unwrap(),
            "legacy-server"
        );
        assert_eq!(program_for_in(&rt, "26.4"), None);
        assert_eq!(
            runtime_release_for_in(&rt, "26.3").as_deref(),
            Some("legacy")
        );
        assert_eq!(runtime_release_for_in(&rt, "26.4"), None);
        assert!(!game_files_ready_for_in(&rt, "26.3"));
        let gf263 = game_files(&rt, "26.3");
        fs::create_dir_all(&gf263).unwrap();
        fs::write(gf263.join("sunrise-resources.json"), "{}").unwrap();
        assert!(game_files_ready_for_in(&rt, "26.3"));
        assert!(!game_files_ready_for_in(&rt, "26.4"));
    }

    #[cfg(unix)]
    #[test]
    fn point_uses_unique_sibling_staging_paths_and_cleans_up() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let link_263 = root.join("current-26.3");
        let link_264 = root.join("current-26.4");
        let staged_263 = staging_link_path(&link_263).unwrap();
        let staged_264 = staging_link_path(&link_264).unwrap();
        assert_ne!(staged_263, staged_264);
        assert_eq!(staged_263.parent(), Some(root));
        assert_eq!(staged_264.parent(), Some(root));
        let name_263 = staged_263.file_name().unwrap().to_string_lossy();
        let name_264 = staged_264.file_name().unwrap().to_string_lossy();
        assert!(name_263.starts_with(".current-26.3.switching."));
        assert!(name_264.starts_with(".current-26.4.switching."));

        let target_263 = root.join("releases/v263");
        let target_264 = root.join("releases/v264");
        fs::create_dir_all(&target_263).unwrap();
        fs::create_dir_all(&target_264).unwrap();
        point(&link_263, &target_263).unwrap();
        point(&link_264, &target_264).unwrap();
        assert_eq!(
            fs::canonicalize(&link_263).unwrap(),
            fs::canonicalize(&target_263).unwrap()
        );
        assert_eq!(
            fs::canonicalize(&link_264).unwrap(),
            fs::canonicalize(&target_264).unwrap()
        );

        let blocked = root.join("current-26.5");
        fs::create_dir_all(blocked.join("keep")).unwrap();
        assert!(point(&blocked, &target_264).is_err());

        let leftovers: Vec<_> = fs::read_dir(root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains("switching"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "leftover staging links: {leftovers:?}"
        );
    }

    #[test]
    fn runtime_for_dir_resolves_persisted_game_version_without_cross_line_fallback() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let rt = root.join("runtime");
        let make_build = |tag: &str, mc: &str| {
            let version = root.join("versions").join(tag);
            let resources = version.join(".local/sunrise-client").join(mc);
            fs::create_dir_all(&resources).unwrap();
            fs::write(version.join(PROGRAM), format!("server-{tag}")).unwrap();
            fs::write(
                version.join("research-lock.json"),
                json!({"minecraft": {"version": mc}}).to_string(),
            )
            .unwrap();
            fs::write(resources.join("sunrise-resources.json"), "{}").unwrap();
            (version, resources)
        };
        let (v1, r1) = make_build("v263", "26.3");
        let (v2, r2) = make_build("v264", "26.4");
        set_up_in(&rt, &v1, "v263", "26.3", &r1).unwrap();
        set_up_in(&rt, &v2, "v264", "26.4", &r2).unwrap();

        let dir_264 = root.join("servers/mc264");
        let dir_2641 = root.join("servers/mc2641");
        let dir_legacy = root.join("servers/legacy");
        let dir_corrupt = root.join("servers/corrupt");
        for dir in [&dir_264, &dir_2641, &dir_legacy, &dir_corrupt] {
            fs::create_dir_all(dir).unwrap();
        }
        write_server_game_version(&dir_264, " 26.4\n").unwrap();
        write_server_game_version(&dir_2641, "26.4.1").unwrap();
        assert!(write_server_game_version(&dir_corrupt, "../26.3").is_err());
        fs::write(dir_corrupt.join(GAME_VERSION_FILE), "../26.3").unwrap();

        assert_eq!(server_game_version(&dir_264).as_deref(), Some("26.4"));
        assert_eq!(server_game_version(&dir_legacy), None);
        assert_eq!(server_game_version(&dir_corrupt), None);

        let rt_264 = runtime_for_dir_in(&rt, &dir_264).unwrap();
        assert_eq!(rt_264.release_link, rt.join("current-26.4"));
        assert_eq!(rt_264.program, rt.join("current-26.4").join(PROGRAM));
        assert_eq!(
            fs::canonicalize(&rt_264.release_link).unwrap(),
            fs::canonicalize(rt.join("releases/v264")).unwrap()
        );

        assert_eq!(runtime_for_dir_in(&rt, &dir_2641), None);
        assert_eq!(runtime_for_dir_in(&rt, &dir_corrupt), None);

        let rt_legacy = runtime_for_dir_in(&rt, &dir_legacy).unwrap();
        assert_eq!(rt_legacy.release_link, rt.join("current"));
        assert_eq!(
            fs::canonicalize(&rt_legacy.release_link).unwrap(),
            fs::canonicalize(rt.join("releases/v263")).unwrap()
        );

        // A legacy-only runtime (no current-26.3 link) still serves 26.3, never 26.4.
        let legacy_rt = root.join("legacy-runtime");
        let legacy_rel = legacy_rt.join("releases/old");
        fs::create_dir_all(&legacy_rel).unwrap();
        fs::write(legacy_rel.join(PROGRAM), "old-server").unwrap();
        point(&legacy_rt.join("current"), &legacy_rel).unwrap();
        let dir_263 = root.join("servers/mc263");
        fs::create_dir_all(&dir_263).unwrap();
        write_server_game_version(&dir_263, "26.3").unwrap();
        assert_eq!(
            runtime_for_dir_in(&legacy_rt, &dir_263)
                .unwrap()
                .release_link,
            legacy_rt.join("current")
        );
        assert_eq!(runtime_for_dir_in(&legacy_rt, &dir_264), None);
    }
}
