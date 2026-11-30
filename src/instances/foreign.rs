//! Profiles other launchers keep, found on this computer so a new profile can start from their
//! worlds, options and packs. Nothing here changes what it reads: `import_sources` only looks,
//! and a copy leaves the other launcher's folder as it was. Mods are never brought along, as
//! another launcher's mods don't run in Sunrise.
use super::*;
use crate::native_mods::Cancellation;
use crate::sources::{self, Folders, Os};
use serde::Serialize;

mod copy;
mod launchers;
#[cfg(test)]
mod tests;

pub use copy::Progress;

/// What a game folder holds that an import can bring, with how many of each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Contents {
    pub worlds: usize,
    /// `options.txt`, where the keys are too.
    pub options: bool,
    pub resource_packs: usize,
    pub shader_packs: usize,
    pub screenshots: usize,
    /// The Multiplayer list, `servers.dat`.
    pub servers: bool,
    /// Counted to say they stay behind: they are never imported.
    pub mods: usize,
}

impl Contents {
    /// Reads `game`, a game folder. Whatever can't be read counts as absent.
    pub fn read(game: &Path) -> Self {
        let file = |name: &str| {
            game.join(name)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        };
        Self {
            worlds: launchers::count_children(&game.join("saves"), |p| {
                p.join("level.dat").is_file()
            }),
            options: file(crate::paths::OPTIONS),
            resource_packs: launchers::count_children(&game.join("resourcepacks"), |_| true),
            shader_packs: launchers::count_children(&game.join("shaderpacks"), |_| true),
            screenshots: launchers::count_children(&game.join("screenshots"), |p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["png", "jpg", "jpeg"]
                        .iter()
                        .any(|x| e.eq_ignore_ascii_case(x))
                })
            }),
            servers: file("servers.dat"),
            mods: launchers::count_children(&game.join("mods"), |_| true),
        }
    }

    /// Whether there is anything an import could bring.
    pub fn any(&self) -> bool {
        self.worlds > 0
            || self.options
            || self.resource_packs > 0
            || self.shader_packs > 0
            || self.screenshots > 0
            || self.servers
    }
}

/// One profile of another launcher.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Foreign {
    /// The launcher's name: "Prism Launcher".
    pub launcher: String,
    pub name: String,
    /// The game folder: where its saves, options and packs are.
    pub folder: PathBuf,
    pub version: Option<String>,
    /// When it was last played, in seconds since 1970, where the launcher records that.
    pub last_played: Option<u64>,
    /// The seconds played, where the launcher records that.
    pub played_secs: Option<u64>,
    pub contents: Contents,
}

impl Foreign {
    /// What `instance import-from` takes: the launcher, a slash and the name.
    pub fn key(&self) -> String {
        format!("{}/{}", slug_of(&self.launcher), self.name)
    }

    /// What an import of it offers: each part that exists, all on, and the play time when the
    /// launcher kept one. Mods are never on.
    pub fn offered(&self) -> CopyOptions {
        let c = &self.contents;
        CopyOptions {
            play_time: self.played_secs.is_some() || self.last_played.is_some(),
            worlds: c.worlds > 0,
            options: c.options,
            resource_packs: c.resource_packs > 0,
            screenshots: c.screenshots > 0,
            shader_packs: c.shader_packs > 0,
            servers: c.servers,
            mods: false,
        }
    }
}

/// A launcher's name as one lowercase word, for keys: "Prism Launcher" is `prism-launcher`.
fn slug_of(launcher: &str) -> String {
    super::create::slug(launcher)
}

/// Every profile of the launchers found on this computer, by launcher in the order of
/// `sources::known_folders`, each launcher's by name. Sunrise's own game folder is left out.
pub fn import_sources() -> Vec<Foreign> {
    let Some(folders) = Folders::current() else {
        return Vec::new();
    };
    import_sources_in(Os::current(), &folders, &[backend::game_home()])
}

/// [`import_sources`] for `os` and `folders`, never listing a game folder inside `own`.
pub fn import_sources_in(os: Os, folders: &Folders, own: &[PathBuf]) -> Vec<Foreign> {
    let roots = import_launchers_in(os, folders)
        .into_iter()
        .flat_map(|l| l.roots.into_iter().map(move |root| (l.name, root)));
    read_roots(roots, own)
}

/// A launcher found on this computer, before its profiles are read: its name as `sources`
/// spells it, and the folders it keeps them in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportLauncher {
    name: &'static str,
    roots: Vec<PathBuf>,
}

impl ImportLauncher {
    /// Its name as shown: "Prism Launcher".
    pub fn name(&self) -> &str {
        launchers::shown_name(self.name)
    }

    /// The first folder it was found in.
    pub fn folder(&self) -> &Path {
        &self.roots[0]
    }
}

/// The launchers whose folders are on this computer: Horizon (this launcher's earlier name) first
/// when the caller found its `horizon` folders, then the others in `sources::known_folders` order.
/// Only whether each folder is there is looked at (and a launcher's own game folder, whether it
/// holds anything), so it is quick; [`import_from`] reads one.
pub fn import_launchers(horizon: Option<HorizonFolders>) -> Vec<ImportLauncher> {
    let horizon = horizon.map(|folders| ImportLauncher {
        name: launchers::HORIZON,
        roots: vec![folders.game, folders.launcher],
    });
    let others =
        Folders::current().map_or_else(Vec::new, |f| import_launchers_in(Os::current(), &f));
    horizon.into_iter().chain(others).collect()
}

/// Where the earlier Horizon launcher keeps its game folder and its own files, as
/// `carry_over::horizon_roots` finds them.
pub struct HorizonFolders {
    pub game: PathBuf,
    pub launcher: PathBuf,
}

/// [`import_launchers`] for `os` and `folders`.
pub fn import_launchers_in(os: Os, folders: &Folders) -> Vec<ImportLauncher> {
    let mut found: Vec<ImportLauncher> = Vec::new();
    let known = sources::known_folders(os, folders)
        .into_iter()
        .chain(sources::import_only_folders(os, folders));
    let listed = known.filter(|(name, root)| root.is_dir() && launchers::worth_listing(name, root));
    for (name, root) in listed {
        match found.iter_mut().find(|l| l.name == name) {
            Some(launcher) => launcher.roots.push(root),
            None => found.push(ImportLauncher {
                name,
                roots: vec![root],
            }),
        }
    }
    found
}

/// The profiles of `launcher`, by name. Sunrise's own game folder is left out.
pub fn import_from(launcher: &ImportLauncher) -> Vec<Foreign> {
    let own = [backend::game_home()];
    if launcher.name == launchers::HORIZON {
        // Its game folder, then its launcher folder (`import_launchers`).
        let (game, folder) = (&launcher.roots[0], &launcher.roots[1]);
        return keep(launchers::horizon(game, folder), &own);
    }
    let roots = launcher
        .roots
        .iter()
        .map(|root| (launcher.name, root.clone()));
    read_roots(roots, &own)
}

/// The profiles in each launcher folder of `roots`, each launcher's by name, every game folder
/// once and none inside `own`.
fn read_roots(
    roots: impl Iterator<Item = (&'static str, PathBuf)>,
    own: &[PathBuf],
) -> Vec<Foreign> {
    let batches = roots.flat_map(|(launcher, root)| {
        let mut batch = launchers::read_launcher(launcher, &root);
        batch.sort_by_cached_key(|f| f.name.to_lowercase());
        batch
    });
    keep(batches, own)
}

/// `found` in its order, every game folder once and none inside `own`.
fn keep(found: impl IntoIterator<Item = Foreign>, own: &[PathBuf]) -> Vec<Foreign> {
    let own: Vec<PathBuf> = own.iter().filter_map(|p| p.canonicalize().ok()).collect();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut kept = Vec::new();
    for entry in found {
        let Ok(real) = entry.folder.canonicalize() else {
            continue;
        };
        if own
            .iter()
            .any(|o| real.starts_with(o) || o.starts_with(&real))
            || seen.contains(&real)
        {
            continue;
        }
        seen.push(real);
        kept.push(entry);
    }
    kept
}

/// The profile `spec` names among `all`: `launcher/name` (the launcher as [`Foreign::key`]
/// writes it or as its name is spelled, in any case), or a name or launcher alone when only one
/// profile matches.
pub fn find_import<'a>(all: &'a [Foreign], spec: &str) -> Result<&'a Foreign, ProfileError> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let launcher_is = |f: &Foreign, l: &str| same(&slug_of(&f.launcher), &slug_of(l));
    let matches: Vec<&Foreign> = match spec.split_once('/') {
        Some((launcher, name)) => all
            .iter()
            .filter(|f| launcher_is(f, launcher) && same(&f.name, name))
            .collect(),
        None => all
            .iter()
            .filter(|f| same(&f.name, spec) || launcher_is(f, spec))
            .collect(),
    };
    match matches[..] {
        [one] => Ok(one),
        [] => Err(crate::i18n::trf(
            "No profile of another launcher is called {name}.",
            &[("name", spec)],
        )
        .into()),
        _ => Err(crate::i18n::trf(
            "More than one profile matches {name}: write it as launcher/name.",
            &[("name", spec)],
        )
        .into()),
    }
}

/// A game folder the player picked, read like the launchers' own: a profile folder of Prism
/// Launcher, the Modrinth App, ATLauncher, GDLauncher or CurseForge, or a plain game folder
/// (with `.minecraft` or `minecraft` in it, or the saves and options right there).
pub fn read_import_folder(folder: &Path) -> Result<Foreign, ProfileError> {
    launchers::read_folder(folder)
        .ok_or_else(|| crate::i18n::tr("There is nothing in that folder to import.").into())
}

/// Creates the profile `name` from `from`'s game folder, bringing what `options` keep (never
/// mods), and reports to `progress` as it copies. `cancel` stops it; a stop or any error leaves
/// no profile and no half-copied folder. `picture` and `choose` are [`create_with`]'s.
pub fn create_importing(
    name: &str,
    from: &Foreign,
    options: CopyOptions,
    cancel: &Cancellation,
    progress: &Progress,
    picture: Option<Option<&[u8]>>,
    choose: impl FnOnce(&mut Meta),
) -> Result<Instance, ProfileError> {
    let request = ImportRequest {
        name,
        from,
        options,
        cancel,
        progress,
    };
    create_importing_in(
        &backend::game_home(),
        &backend::data_dir(),
        request,
        picture,
        choose,
    )
}

/// One import as [`create_importing`] is asked for it: the new profile's name, the other
/// launcher's profile it starts from, the parts it brings, and the stop and progress the copy
/// answers to.
pub(super) struct ImportRequest<'a> {
    pub(super) name: &'a str,
    pub(super) from: &'a Foreign,
    pub(super) options: CopyOptions,
    pub(super) cancel: &'a Cancellation,
    pub(super) progress: &'a Progress,
}

pub(super) fn create_importing_in(
    game_home: &Path,
    data: &Path,
    request: ImportRequest<'_>,
    picture: Option<Option<&[u8]>>,
    choose: impl FnOnce(&mut Meta),
) -> Result<Instance, ProfileError> {
    let ImportRequest {
        name,
        from,
        options,
        cancel,
        progress,
    } = request;
    let options = CopyOptions {
        mods: false,
        ..options
    };
    let creation = super::create::Creation {
        name,
        copy: None,
        picture,
    };
    super::create::create_staged(
        game_home,
        data,
        creation,
        |meta| {
            choose(meta);
            if options.play_time {
                if let Some(secs) = from.played_secs {
                    meta.played_secs = secs;
                }
                if let Some(when) = from.last_played {
                    meta.last_played = Some(when);
                }
            }
        },
        |_| {},
        |contents| copy::copy_into(from, &options, contents, cancel, progress),
    )
}
