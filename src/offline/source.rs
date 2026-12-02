//! Local-only Minecraft/Prism Launcher source detection and Java discovery for offline mode.
//!
//! Offline mode never downloads Minecraft jars, assets, server jars, or Java runtimes from Mojang.
//! Instead, it uses the player's existing local Prism Launcher folder (`sunrise-prepare --prism-dir`)
//! or local `.minecraft` files.

use crate::backend::{data_dir, Settings};
use crate::i18n::{tr, trf};
use crate::managed_play::Resources;
use crate::{mojang, sources};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Kind of local Minecraft installation detected on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalSourceKind {
    Prism,
    StandardMinecraft,
}

/// A local folder holding Minecraft Java Edition files owned by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSource {
    pub path: PathBuf,
    pub kind: LocalSourceKind,
    pub label: String,
}

impl LocalSource {
    /// Human-readable short description of the detected folder type.
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            LocalSourceKind::Prism => crate::i18n::tr_key("Prism Launcher"),
            LocalSourceKind::StandardMinecraft => crate::i18n::tr_key("Minecraft folder"),
        }
    }
}

/// Detects a Prism Launcher or MultiMC root from a root folder, `instances/<name>`, or its `.minecraft`.
/// Mirrors `sunrise-prepare`'s `prism_game_files` logic so both agree on valid trees.
pub fn detect_prism_root(path: &Path) -> Option<PathBuf> {
    let mut root = None;
    for dir in path.ancestors().take(5) {
        if dir.join("mmc-pack.json").is_file() {
            root = dir
                .ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "instances"))
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .or_else(|| dir.parent().map(Path::to_path_buf));
            break;
        }
        if dir.join("prismlauncher.cfg").is_file()
            || dir.join("meta").join("net.minecraft").is_dir()
            || (dir.join("instances").is_dir()
                && dir.join("libraries").is_dir()
                && dir.join("assets").is_dir())
        {
            root = Some(dir.to_path_buf());
            break;
        }
    }
    let root = root?;
    (root.join("libraries").is_dir() && root.join("assets").is_dir()).then_some(root)
}

/// Classifies a user-chosen or auto-discovered folder as Prism/MultiMC or standard `.minecraft`.
pub fn classify_local_source(path: &Path) -> Option<LocalSource> {
    if !path.is_dir() {
        return None;
    }
    if let Some(root) = detect_prism_root(path) {
        // Keep the specific instance folder if the user pointed to one inside the Prism root.
        let effective = if path.join("mmc-pack.json").is_file() {
            path.to_path_buf()
        } else {
            root
        };
        return Some(LocalSource {
            path: effective,
            kind: LocalSourceKind::Prism,
            label: tr("Prism Launcher").into(),
        });
    }
    if path.join("versions").is_dir() && path.join("assets").is_dir() {
        return Some(LocalSource {
            path: path.to_path_buf(),
            kind: LocalSourceKind::StandardMinecraft,
            label: tr("Minecraft folder").into(),
        });
    }
    None
}

/// Auto-detects usable local Minecraft folders, preferring the configured folder and Prism Launcher.
pub fn auto_detect_sources(configured: Option<&Path>) -> Vec<LocalSource> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = configured.filter(|d| !d.as_os_str().is_empty()) {
        candidates.push(dir.to_path_buf());
    }
    if let Some(env_dir) = std::env::var_os("SUNRISE_MINECRAFT_DIR").filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Some(folders) = sources::Folders::current() {
        let mut known = sources::known_folders(sources::Os::current(), &folders);
        // Prioritize Prism Launcher / MultiMC before official launcher so no separate server.jar is needed.
        known.sort_by_key(|(name, _)| !name.contains("Prism") && !name.contains("MultiMC"));
        candidates.extend(known.into_iter().map(|(_, dir)| dir));
        #[cfg(windows)]
        {
            if let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                candidates.push(local_app.join("Programs").join("PrismLauncher"));
                candidates.push(local_app.join("PrismLauncher"));
            }
        }
    }

    let mut found = Vec::new();
    let mut seen = Vec::new();
    for candidate in candidates {
        if let Some(source) = classify_local_source(&candidate) {
            let key = fs::canonicalize(&source.path).unwrap_or_else(|_| source.path.clone());
            if !seen.contains(&key) {
                seen.push(key);
                found.push(source);
            }
        }
    }
    found
}

/// Collects local Java homes from Prism Launcher's `java/` directory, standard `runtime/` folders,
/// and system-installed JDKs/JREs (never downloading from Mojang).
pub fn collect_local_java_homes(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = Vec::new();
    let mut push_unique = |home: PathBuf| {
        if !homes.contains(&home) {
            homes.push(home);
        }
    };

    // 1. Prism Launcher managed Java installations (`<prism>/java/<jdk>/...`) and standard `runtime/`.
    for dir in dirs {
        let prism_root = detect_prism_root(dir).unwrap_or_else(|| dir.clone());
        let java_dir = prism_root.join("java");
        if let Ok(entries) = fs::read_dir(&java_dir) {
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children {
                if let Some(home) = crate::java::home_in(&child) {
                    push_unique(home);
                } else if child.is_dir() {
                    if let Ok(nested) = fs::read_dir(&child) {
                        for sub in nested.flatten().map(|e| e.path()) {
                            if let Some(home) = crate::java::home_in(&sub) {
                                push_unique(home);
                            }
                        }
                    }
                }
            }
        }
        for home in crate::java::minecraft_runtimes(&dir.join("runtime")) {
            push_unique(home);
        }
    }

    // 2. Installed system JDKs/JREs (JAVA_HOME, PATH, Program Files, ~/.jdks).
    for runtime in crate::java::installed() {
        push_unique(runtime.home);
    }

    homes
}

/// Finds a local Java installation of major version `major`, never downloading from Mojang.
pub fn find_local_java(major: i64, compiler: bool, dirs: &[PathBuf]) -> Result<PathBuf, String> {
    let find = if compiler {
        crate::jdk::find
    } else {
        crate::jdk::find_runtime
    };
    if let Ok(jdk) = find(major, &[]) {
        return Ok(jdk.home());
    }
    let extra = collect_local_java_homes(dirs);
    find(major, &extra).map(|jdk| jdk.home()).map_err(|_| {
        trf(
            "Local Java {major} was not found. Install Java {major} (for example Eclipse Temurin or Prism Launcher's Java) or set JAVA_HOME. Offline mode never downloads runtimes from Mojang.",
            &[("major", &major.to_string())],
        )
    })
}

/// Finds a user-supplied local `server.jar` for standard `.minecraft` folders (never downloads).
fn find_local_server_jar(version: &str, minecraft_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(env_jar) = std::env::var_os("SUNRISE_SERVER_JAR").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(env_jar));
    }
    candidates.push(data_dir().join("server-jars").join(format!("{version}.jar")));
    candidates.push(minecraft_dir.join("versions").join(version).join("server.jar"));
    candidates.push(minecraft_dir.join(format!("server-{version}.jar")));
    candidates.push(minecraft_dir.join("server.jar"));
    candidates.into_iter().find(|p| p.is_file())
}

/// Builds a strictly local `sunrise-prepare` command for offline mode with zero Mojang downloads.
pub fn build_local_preparer_command(
    dir: &Path,
    binary: &Path,
    version: &str,
    major: i64,
    needs_jdk: bool,
    reused: bool,
    explicit_minecraft: Option<&Path>,
    os: &str,
    cancel: &std::sync::atomic::AtomicBool,
    log: &dyn Fn(String),
) -> Result<(Command, PathBuf), String> {
    let settings_dir = Settings::load().minecraft_dir;
    let configured = explicit_minecraft.or(settings_dir.as_deref());
    let detected = auto_detect_sources(configured);

    // If the user explicitly picked a folder, validate it clearly instead of silently falling back.
    let source = if let Some(explicit) = explicit_minecraft.filter(|d| !d.as_os_str().is_empty()) {
        classify_local_source(explicit).ok_or_else(|| {
            trf(
                "{path} is not a recognized Prism Launcher or Minecraft folder. Choose a folder containing Prism Launcher (libraries + assets) or a .minecraft directory.",
                &[("path", &explicit.display().to_string())],
            )
        })?
    } else if let Some(first) = detected.into_iter().next() {
        first
    } else {
        return Err(tr(
            "No local Prism Launcher or Minecraft folder found. Open Settings -> Game -> Minecraft folder and choose your Prism Launcher folder. Offline mode never downloads Minecraft from Mojang.",
        )
        .into());
    };

    let mut java_search = vec![source.path.clone()];
    if let Some(root) = detect_prism_root(&source.path) {
        java_search.push(root);
    }
    java_search.push(data_dir().join("minecraft"));
    if let Some(folders) = sources::Folders::current() {
        java_search.extend(
            sources::known_folders(sources::Os::current(), &folders)
                .into_iter()
                .map(|(_, d)| d),
        );
        java_search.extend(sources::java_only_folders(sources::Os::current(), &folders));
    }

    let java_home = find_local_java(major, needs_jdk, &java_search)?;

    let mut cmd = Command::new(binary);
    crate::backend::with_java(&mut cmd, &java_home);
    cmd.current_dir(dir).arg("--root").arg(dir);

    match source.kind {
        LocalSourceKind::Prism => {
            log(trf(
                "Preparing offline from local Prism Launcher folder: {path}",
                &[("path", &source.path.display().to_string())],
            ));
            if !reused {
                cmd.arg("--prepare");
            }
            cmd.arg("--prism-dir")
                .arg(&source.path)
                .arg("--java-home")
                .arg(&java_home)
                .arg("--complete");
            Resources::invalidate(dir).map_err(|e| e.to_string())?;
            Ok((cmd, source.path))
        }
        LocalSourceKind::StandardMinecraft => {
            log(trf(
                "Preparing offline from local Minecraft folder: {path}",
                &[("path", &source.path.display().to_string())],
            ));
            let pins = fs::read_to_string(dir.join("research-lock.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|lock| sources::Pins::read(&lock))
                .ok_or_else(|| {
                    tr("The version's research-lock.json doesn't pin the Minecraft files")
                        .to_string()
                })?;
            let own = data_dir().join("minecraft");
            let local_sources = vec![source.path.clone(), own.clone()];
            let store = sources::Store {
                dir: &own,
                sources: &local_sources,
            };
            mojang::assemble_local(&pins, &store, os, cancel)?;
            if !reused {
                let server_jar = find_local_server_jar(version, &source.path).ok_or_else(|| {
                    trf(
                        "Local server.jar for Minecraft {version} was not found. Point Minecraft folder to your Prism Launcher folder (no separate server.jar needed), or set SUNRISE_SERVER_JAR to your local server jar.",
                        &[("version", version)],
                    )
                })?;
                cmd.args(["--prepare", "--server-jar"]).arg(server_jar);
            }
            cmd.arg("--minecraft-dir")
                .arg(&own)
                .arg("--java-home")
                .arg(&java_home)
                .arg("--complete");
            Resources::invalidate(dir).map_err(|e| e.to_string())?;
            Ok((cmd, own))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_prism_root_from_root_and_instance_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("PrismLauncher");
        fs::create_dir_all(root.join("libraries")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::create_dir_all(root.join("instances/mc263/.minecraft")).unwrap();
        fs::write(root.join("prismlauncher.cfg"), "General").unwrap();
        fs::write(root.join("instances/mc263/mmc-pack.json"), "{}").unwrap();

        assert_eq!(detect_prism_root(&root), Some(root.clone()));
        assert_eq!(
            detect_prism_root(&root.join("instances/mc263")),
            Some(root.clone())
        );
        assert_eq!(
            detect_prism_root(&root.join("instances/mc263/.minecraft")),
            Some(root.clone())
        );

        let classified_root = classify_local_source(&root).unwrap();
        assert_eq!(classified_root.kind, LocalSourceKind::Prism);
        assert_eq!(classified_root.path, root);

        let classified_inst = classify_local_source(&root.join("instances/mc263")).unwrap();
        assert_eq!(classified_inst.kind, LocalSourceKind::Prism);
        assert_eq!(classified_inst.path, root.join("instances/mc263"));
    }

    #[test]
    fn classifies_standard_minecraft_and_rejects_empty_folders() {
        let dir = tempfile::tempdir().unwrap();
        assert!(classify_local_source(dir.path()).is_none());

        let mc = dir.path().join(".minecraft");
        fs::create_dir_all(mc.join("versions")).unwrap();
        fs::create_dir_all(mc.join("assets")).unwrap();
        let classified = classify_local_source(&mc).unwrap();
        assert_eq!(classified.kind, LocalSourceKind::StandardMinecraft);
        assert_eq!(classified.path, mc);
    }

    #[test]
    fn collects_prism_managed_java_homes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("PrismLauncher");
        let java_bin = root.join("java/temurin-25/bin");
        fs::create_dir_all(&java_bin).unwrap();
        fs::create_dir_all(root.join("libraries")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("prismlauncher.cfg"), "").unwrap();
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        fs::write(java_bin.join(exe), b"").unwrap();

        let homes = collect_local_java_homes(&[root.clone()]);
        assert!(homes.contains(&root.join("java/temurin-25")));
    }
}
