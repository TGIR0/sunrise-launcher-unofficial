use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Every regular file under `root`, with its bytes.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    if !root.is_dir() {
        return out;
    }
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if crate::native_cache::linked(&meta) {
                continue;
            }
            if meta.is_dir() {
                todo.push(path);
            } else if meta.is_file() {
                out.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    out
}

fn make_horizon_fixture(base: &Path) -> (PathBuf, PathBuf, Roots) {
    let &(old_launcher, old_game, _) = crate::identity::EARLIER
        .first()
        .expect("EARLIER must list Horizon");
    let data = base.join("data");
    let config = base.join("config");
    let from_launcher = data.join(old_launcher);
    let from_game = data.join(old_game);
    let background = from_game.join("screenshots/a.png");

    fs::create_dir_all(from_launcher.join("cache")).unwrap();
    fs::create_dir_all(from_game.join("saves/World")).unwrap();
    fs::create_dir_all(from_game.join("resourcepacks")).unwrap();
    fs::create_dir_all(from_game.join("sunrise-mods")).unwrap();
    fs::create_dir_all(from_game.join("instances/modded/cache")).unwrap();
    fs::create_dir_all(from_game.join(".horizon-cache/mod-content")).unwrap();

    let settings = serde_json::json!({ "background": background, "language": "fr" });
    fs::write(from_launcher.join("settings.json"), settings.to_string()).unwrap();
    fs::write(from_launcher.join("accounts.json"), r#"{"accounts":[]}"#).unwrap();
    fs::write(from_launcher.join("cache/big.bin"), [7u8; 64]).unwrap();
    fs::write(from_game.join("saves/World/level.dat"), [1, 2, 3]).unwrap();
    fs::write(from_game.join("resourcepacks/pack.zip"), [4, 5, 6, 7]).unwrap();
    fs::write(from_game.join("sunrise-mods/mod.smod"), [8, 9]).unwrap();
    fs::write(from_game.join("options.txt"), "fov:90").unwrap();
    fs::write(from_game.join("instances/modded/cache/kept.txt"), "kept").unwrap();
    fs::write(
        from_game.join(".horizon-cache/mod-content/blocks.json"),
        "{}",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        from_launcher.join("settings.json"),
        from_game.join(".horizon-cache/mod-content/link.json"),
    )
    .unwrap();

    let source = Roots {
        launcher: from_launcher,
        game: from_game,
        build: data.join(old_launcher),
    };
    (data, config, source)
}

#[test]
fn fresh_start_with_horizon_data_copies_nothing_until_accepted() {
    let root = tempfile::tempdir().unwrap();
    let (data, config, source) = make_horizon_fixture(root.path());
    let launcher = crate::identity::launcher_folder_in(&data);
    let game = crate::identity::game_folder_in(&data);

    // Startup cleanup runs with Horizon data present: nothing is copied into Sunrise.
    cleanup_partial_in(&launcher);
    assert!(!launcher.exists(), "startup must not copy launcher state");
    assert!(!game.exists(), "startup must not copy game files");

    // Background detection reads and measures Horizon data without copying anything.
    let preview = detect_preview_in(&data, &config)
        .unwrap()
        .expect("Horizon data should be detected");
    assert_eq!(preview.source.launcher, source.launcher);
    assert_eq!(preview.source.game, source.game);
    assert!(preview.has_worlds);
    assert!(preview.has_packs);
    assert!(preview.has_mods);
    assert!(preview.has_settings);
    assert!(preview.total_bytes > 0);
    assert!(!launcher.exists(), "detection must not copy launcher state");
    assert!(!game.exists(), "detection must not copy game files");
}

#[test]
fn partial_carry_over_and_leftover_are_cleaned_up_without_finishing() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let launcher = crate::identity::launcher_folder_in(&data);
    let game = crate::identity::game_folder_in(&data);
    let stage = launcher.with_file_name(".carry-over");
    let lock = launcher.with_file_name(".carry-over.lock");
    let leftover = launcher.with_file_name(LEFTOVER);

    // Even a stage with a `complete` marker from an older launcher is removed without finishing.
    fs::create_dir_all(stage.join("launcher")).unwrap();
    fs::write(stage.join("launcher/accounts.json"), "{}").unwrap();
    fs::create_dir_all(stage.join("game/saves/World")).unwrap();
    fs::write(stage.join("game/saves/World/level.dat"), [1, 2, 3]).unwrap();
    fs::write(stage.join("complete"), b"").unwrap();
    fs::write(&lock, b"").unwrap();
    fs::create_dir_all(leftover.join("cache")).unwrap();
    fs::write(leftover.join("cache/tmp"), b"x").unwrap();

    cleanup_partial_in(&launcher);

    assert!(!stage.exists(), "partial .carry-over must be removed");
    assert!(!lock.exists(), ".carry-over.lock must be removed");
    assert!(
        !leftover.exists(),
        "cache-only .carry-over-leftover must be removed"
    );
    assert!(
        !launcher.exists() && !game.exists(),
        "cleanup must never finish or resume an interrupted carry-over"
    );

    // A leftover holding player files is kept untouched.
    fs::create_dir_all(&leftover).unwrap();
    fs::write(leftover.join("accounts.json"), b"[]").unwrap();
    cleanup_partial_in(&launcher);
    assert_eq!(fs::read(leftover.join("accounts.json")).unwrap(), b"[]");
}

#[test]
fn accepted_import_copies_data_rewrites_paths_and_leaves_horizon_untouched() {
    let root = tempfile::tempdir().unwrap();
    let (data, config, source) = make_horizon_fixture(root.path());
    let before = (files(&source.launcher), files(&source.game));

    let target = Roots {
        launcher: crate::identity::launcher_folder_in(&data),
        game: crate::identity::game_folder_in(&data),
        build: crate::identity::launcher_folder_in(&data),
    };
    let preview = detect_preview_in(&data, &config).unwrap().unwrap();
    let mut steps = Vec::new();
    let outcome = import_into(&preview.source, &target, &Cancel::default(), |p| {
        steps.push(p.step);
    })
    .unwrap();

    assert!(steps.contains(&Step::Scanning));
    assert!(steps.contains(&Step::Copying));
    assert!(steps.contains(&Step::Finishing));
    assert_eq!(outcome.files_copied, preview.file_count);
    assert_eq!(outcome.bytes_copied, preview.total_bytes);

    assert_eq!(
        (files(&source.launcher), files(&source.game)),
        before,
        "Horizon's own folders must stay untouched"
    );
    assert_eq!(
        fs::read(target.game.join("saves/World/level.dat")).unwrap(),
        [1, 2, 3]
    );
    assert_eq!(
        fs::read(target.game.join("resourcepacks/pack.zip")).unwrap(),
        [4, 5, 6, 7]
    );
    assert_eq!(
        fs::read(target.game.join("sunrise-mods/mod.smod")).unwrap(),
        [8, 9]
    );
    assert_eq!(
        fs::read_to_string(target.game.join("instances/modded/cache/kept.txt")).unwrap(),
        "kept"
    );
    assert!(!target.launcher.join("cache").exists());
    assert!(!target.game.join(".horizon-cache").exists());

    // Paths inside settings.json are rewritten to Sunrise's game folder, and prompted is persisted.
    let copied: serde_json::Value =
        serde_json::from_slice(&fs::read(target.launcher.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        copied["background"].as_str().map(PathBuf::from),
        Some(target.game.join("screenshots/a.png"))
    );
    assert_eq!(copied["language"], "fr");
    assert_eq!(copied["horizon_import_prompted"], true);

    // Existing Sunrise files are never overwritten by a later import.
    fs::write(target.game.join("saves/World/level.dat"), [9, 9, 9]).unwrap();
    import_into(&preview.source, &target, &Cancel::default(), |_| {}).unwrap();
    assert_eq!(
        fs::read(target.game.join("saves/World/level.dat")).unwrap(),
        [9, 9, 9]
    );

    // No transient staging directories remain.
    assert!(fs::read_dir(target.launcher.parent().unwrap())
        .unwrap()
        .flatten()
        .all(|e| !e
            .file_name()
            .to_string_lossy()
            .starts_with(".horizon-import-")));
}

#[test]
fn cancelled_import_cleans_up_staging_without_modifying_either_side() {
    let root = tempfile::tempdir().unwrap();
    let (data, _config, source) = make_horizon_fixture(root.path());
    let before_horizon = (files(&source.launcher), files(&source.game));

    let target = Roots {
        launcher: crate::identity::launcher_folder_in(&data),
        game: crate::identity::game_folder_in(&data),
        build: crate::identity::launcher_folder_in(&data),
    };
    fs::create_dir_all(&target.launcher).unwrap();
    fs::create_dir_all(&target.game).unwrap();
    fs::write(target.game.join("existing.txt"), b"sunrise").unwrap();
    let before_sunrise = (files(&target.launcher), files(&target.game));

    let cancel = Cancel::default();
    let err = import_into(&source, &target, &cancel, |p| {
        if p.step == Step::Copying && p.files_done >= 1 {
            cancel.cancel();
        }
    })
    .unwrap_err();
    assert_eq!(err, ImportError::Cancelled);

    assert_eq!(
        (files(&source.launcher), files(&source.game)),
        before_horizon,
        "Horizon files must stay untouched on cancel"
    );
    assert_eq!(
        (files(&target.launcher), files(&target.game)),
        before_sunrise,
        "Sunrise files must stay untouched on cancel"
    );
    assert!(fs::read_dir(target.launcher.parent().unwrap())
        .unwrap()
        .flatten()
        .all(|e| !e
            .file_name()
            .to_string_lossy()
            .starts_with(".horizon-import-")));
}

#[test]
fn not_now_choice_is_persisted_in_settings() {
    let root = tempfile::tempdir().unwrap();
    let mut settings = crate::backend::Settings::default();
    assert!(!settings.horizon_import_prompted);
    settings.horizon_import_prompted = true;
    settings.save_to(root.path()).unwrap();

    let reloaded = crate::backend::Settings::load_from(root.path());
    assert!(reloaded.horizon_import_prompted);

    // Invalid non-boolean value falls back to false without dropping other settings.
    fs::write(
        root.path().join(crate::paths::SETTINGS),
        r#"{"horizon_import_prompted":"yes","sidebar_expanded":true}"#,
    )
    .unwrap();
    let recovered = crate::backend::Settings::load_from(root.path());
    assert!(!recovered.horizon_import_prompted);
    assert!(recovered.sidebar_expanded);
}

#[test]
fn import_merges_instances_settings_and_servers_into_default_initialized_sunrise() {
    let root = tempfile::tempdir().unwrap();
    let (data, _config, source) = make_horizon_fixture(root.path());

    // Add Horizon's named profile (with a path under Horizon's launcher folder), extra settings,
    // and servers.json entries.
    let horizon_java = source.launcher.join("java/21");
    let horizon_server = source.launcher.join("servers/smp");
    fs::write(
        source.launcher.join("instances.json"),
        serde_json::json!({
            "instances": {
                "sunrise": { "name": "Horizon Default", "channel": "dev" },
                "modded": {
                    "name": "Modded",
                    "channel": "nightly",
                    "java": { "home": horizon_java }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        source.launcher.join("servers.json"),
        serde_json::json!([
            { "name": "Existing", "dir": "/srv/shared" },
            { "name": "Horizon SMP", "dir": horizon_server }
        ])
        .to_string(),
    )
    .unwrap();

    // Start from a default-initialized Sunrise profile + settings.json written by accepting import
    // (horizon_import_prompted = true) + an existing Sunrise server entry.
    let target = Roots {
        launcher: crate::identity::launcher_folder_in(&data),
        game: crate::identity::game_folder_in(&data),
        build: crate::identity::launcher_folder_in(&data),
    };
    crate::instances::initialize_default_in(&target.game, &target.launcher).unwrap();
    assert!(target.launcher.join("instances.json").is_file());

    let sunrise_settings = crate::backend::Settings {
        horizon_import_prompted: true,
        theme: Some("twilight".to_string()),
        ..crate::backend::Settings::default()
    };
    sunrise_settings.save_to(&target.launcher).unwrap();

    fs::write(
        target.launcher.join("servers.json"),
        serde_json::json!([
            { "name": "Existing", "dir": "/srv/shared" }
        ])
        .to_string(),
    )
    .unwrap();

    import_into(&source, &target, &Cancel::default(), |_| {}).unwrap();

    // instances.json keeps Sunrise's default entry and adds Horizon's named profile with rewritten path.
    let instances_json: serde_json::Value =
        serde_json::from_slice(&fs::read(target.launcher.join("instances.json")).unwrap()).unwrap();
    assert_eq!(instances_json["instances"]["sunrise"]["channel"], "stable");
    assert!(instances_json["instances"]["sunrise"].get("name").is_none());
    assert_eq!(instances_json["instances"]["modded"]["name"], "Modded");
    assert_eq!(
        instances_json["instances"]["modded"]["java"]["home"]
            .as_str()
            .map(PathBuf::from),
        Some(target.launcher.join("java/21"))
    );

    // settings.json merges Horizon's unset keys (rewritten) without clobbering Sunrise's choices.
    let merged_settings: serde_json::Value =
        serde_json::from_slice(&fs::read(target.launcher.join("settings.json")).unwrap()).unwrap();
    assert_eq!(merged_settings["horizon_import_prompted"], true);
    assert_eq!(merged_settings["theme"], "twilight");
    assert_eq!(merged_settings["language"], "fr");
    assert_eq!(
        merged_settings["background"].as_str().map(PathBuf::from),
        Some(target.game.join("screenshots/a.png"))
    );

    // servers.json appends Horizon's non-duplicate entry with rewritten path.
    let merged_servers: serde_json::Value =
        serde_json::from_slice(&fs::read(target.launcher.join("servers.json")).unwrap()).unwrap();
    let entries = merged_servers.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["dir"], "/srv/shared");
    assert_eq!(entries[1]["name"], "Horizon SMP");
    assert_eq!(
        entries[1]["dir"].as_str().map(PathBuf::from),
        Some(target.launcher.join("servers/smp"))
    );
}
