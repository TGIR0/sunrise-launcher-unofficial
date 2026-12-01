use super::*;
use sunrise_launcher::browser::{download, FileRef, Version};

fn project(id: &str, source: SourceId, kind: Kind) -> Project {
    Project {
        source,
        id: id.into(),
        slug: id.into(),
        title: id.into(),
        summary: String::new(),
        author: String::new(),
        downloads: 0,
        page: String::new(),
        icon: None,
        license: String::new(),
        kind,
        game_versions: vec![],
        loaders: vec![],
        blocked: None,
    }
}

/// A setup's folder with worlds `names` (a `level.dat` each).
fn home(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for n in names {
        let w = dir.path().join("saves").join(n);
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("level.dat"), b"").unwrap();
    }
    dir
}

#[test]
fn the_query_is_restricted_to_one_pack_kind_that_runs() {
    let q = query(
        Scope::Data,
        &"a".repeat(500),
        "1.21.4",
        &PackFilters::default(),
    );
    assert_eq!(q.kind, Kind::DataPack);
    assert_eq!(q.text.chars().count(), TEXT_MAX);
    assert!(!q.everything);
    assert_eq!(q.game, "1.21.4");
    assert_eq!((q.offset, q.limit), (0, LIMIT));
    assert_eq!(
        query(Scope::Resource, "", "g", &PackFilters::default()).kind,
        Kind::ResourcePack
    );
}

#[test]
fn the_filter_row_reaches_the_query() {
    let filters = PackFilters {
        category: Some("vanilla-like".into()),
        show_all: true,
        sort: Some(Sort::Newest),
    };
    let q = query(Scope::Shader, "", "1.21.4", &filters);
    assert!(q.everything);
    assert_eq!(q.filters.categories, ["vanilla-like"]);
    assert_eq!(q.filters.sort(&q.text), Sort::Newest);
    assert_eq!(
        query(Scope::Shader, "", "1.21.4", &PackFilters::default())
            .filters
            .categories,
        Vec::<String>::new()
    );
}

#[test]
fn a_scope_keeps_only_modrinth_hits_of_its_own_kind() {
    let hits = || {
        vec![
            project("a", SourceId::Modrinth, Kind::ResourcePack),
            project("b", SourceId::Modrinth, Kind::DataPack),
            project("c", SourceId::Modrinth, Kind::Mod),
            project("d", SourceId::Modrinth, Kind::Modpack),
            project("e", SourceId::Modrinth, Kind::Shader),
            project("f", SourceId::Sunrise, Kind::ResourcePack),
            project("a", SourceId::Modrinth, Kind::ResourcePack),
        ]
    };
    let ids = |v: Vec<Project>| v.into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(keep(Scope::Resource, hits())), ["a"]);
    assert_eq!(ids(keep(Scope::Data, hits())), ["b"]);
}

#[test]
fn only_a_plain_world_folder_of_the_setup_is_a_target() {
    let home = home(&["One"]);
    let world = home.path().join("saves/One");
    assert_eq!(check_world(home.path(), &world).as_deref(), Ok("One"));

    // Gone, never a world, or in another setup.
    assert!(check_world(home.path(), &home.path().join("saves/Two")).is_err());
    std::fs::create_dir(home.path().join("saves/NoLevel")).unwrap();
    assert!(check_world(home.path(), &home.path().join("saves/NoLevel")).is_err());
    let other = self::home(&["One"]);
    assert!(check_world(home.path(), &other.path().join("saves/One")).is_err());
    // Not directly in saves/.
    assert!(check_world(home.path(), &world.join("..").join("One")).is_err());
    assert!(check_world(home.path(), home.path()).is_err());
}

#[cfg(unix)]
#[test]
fn a_linked_world_or_datapacks_folder_is_refused() {
    use std::os::unix::fs::symlink;
    let home = home(&["One"]);
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("level.dat"), b"").unwrap();
    symlink(elsewhere.path(), home.path().join("saves/Linked")).unwrap();
    assert!(check_world(home.path(), &home.path().join("saves/Linked")).is_err());

    let world = home.path().join("saves/One");
    symlink(elsewhere.path(), world.join("datapacks")).unwrap();
    assert!(check_world(home.path(), &world).is_err());

    let linked_saves = tempfile::tempdir().unwrap();
    symlink(home.path().join("saves"), linked_saves.path().join("saves")).unwrap();
    assert!(check_world(linked_saves.path(), &linked_saves.path().join("saves/One")).is_err());
}

/// Serves bytes that don't match the checksum the version lists.
struct Tampered(Project);

impl browser::Source for Tampered {
    fn id(&self) -> SourceId {
        SourceId::Modrinth
    }
    fn search(&self, _: &Query) -> Result<Vec<Project>, String> {
        Ok(vec![self.0.clone()])
    }
    fn project(&self, _: &str) -> Result<Project, String> {
        Ok(self.0.clone())
    }
    fn versions(&self, _: &Project) -> Result<Vec<Version>, String> {
        Ok(vec![Version {
            id: "v".into(),
            number: "1".into(),
            published: String::new(),
            game_versions: vec![browser::game()],
            loaders: vec!["datapack".into()],
            files: vec![FileRef {
                url: "https://cdn.modrinth.com/x.zip".into(),
                name: "x.zip".into(),
                size: 3,
                sha512: Some("0".repeat(128)),
                sha256: None,
                sha1: None,
                primary: true,
            }],
            required: vec![],
            blocked: None,
        }])
    }
    fn fetch(
        &self,
        file: &FileRef,
        folder: &Path,
        progress: &dyn Fn(f32),
    ) -> Result<PathBuf, String> {
        download::save(file, &b"bad"[..], folder, progress)
    }
}

#[test]
fn a_data_pack_that_fails_its_checksum_puts_nothing_in_the_world() {
    let home = home(&["One"]);
    let world = home.path().join("saves/One");
    let p = project("dp", SourceId::Modrinth, Kind::DataPack);
    let result = installed::install_datapack(
        &Tampered(p),
        &project("dp", SourceId::Modrinth, Kind::DataPack),
        false,
        &world,
        &browser::game(),
        &|_| {},
    );
    assert!(result.is_err(), "a bad checksum must refuse the install");
    assert!(!world.join("datapacks").exists());
}

#[test]
fn shader_scope_searches_shader_packs() {
    assert_eq!(
        query(Scope::Shader, "", "g", &PackFilters::default()).kind,
        Kind::Shader
    );
}

#[test]
fn a_failed_search_keeps_the_packs_it_already_found() {
    use crate::mods::home_tests::in_scratch_launcher;
    in_scratch_launcher(
        "mods::pack_discover::tests::a_failed_search_keeps_the_packs_it_already_found",
        |launcher| {
            let found = project("dp", SourceId::Modrinth, Kind::DataPack);
            launcher.mods_state.packs.seq = 7;
            launcher.mods_state.packs.results = vec![found.clone()];
            launcher.mods_state.packs.status = Status::Done;

            // A source that is unreachable says why, but keeps the packs already found.
            launcher.pack_answer(7, Err("No connection to Modrinth".into()));
            assert_eq!(launcher.mods_state.packs.results, vec![found]);
            assert!(matches!(
                launcher.mods_state.packs.status,
                Status::Failed(_)
            ));

            // A later answer clears the failure, and only the latest search's answer is taken.
            launcher.pack_answer(6, Ok(Vec::new()));
            assert_eq!(launcher.mods_state.packs.results.len(), 1);
            launcher.pack_answer(7, Ok(Vec::new()));
            assert!(launcher.mods_state.packs.results.is_empty());
            assert!(matches!(launcher.mods_state.packs.status, Status::Done));
        },
    );
}
