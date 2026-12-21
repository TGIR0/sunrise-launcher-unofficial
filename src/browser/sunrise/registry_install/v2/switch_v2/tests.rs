use super::*;
use crate::{
    instances::{Channel, Incarnation, Instance, Kind as InstanceKind},
    native_mods::{Cancellation, LeftOut, Why},
};

#[test]
fn v2_profile_switch_refuses_pack_without_fetching_index() {
    let dir = tempfile::tempdir().unwrap();
    let instance = Instance {
        id: "pack-1".into(),
        name: "Pack".into(),
        home: dir.path().to_path_buf(),
        work: dir.path().to_path_buf(),
        version: None,
        channel: Channel::Dev,
        game_line: GameLine::legacy(),
        kind: InstanceKind::Pack,
        group: None,
        icon: None,
        native_profile: Default::default(),
        last_played: None,
        played: Default::default(),
        launch: Default::default(),
        incarnation: Some(Incarnation::of(dir.path(), dir.path()).unwrap()),
    };
    let cancel = Cancellation::default();
    let hooks = V2SwitchHooks {
        switch: SwitchHooks {
            cancellation: &cancel,
            progress: &|_| {},
            approve: &|_| Ok(SwitchDecision::Cancel),
            at_cutoff: &|| Ok(()),
        },
        confirm_publisher_change: None,
        pin_dir: None,
        recover_held: false,
    };
    let target = Target::of(&instance).unwrap();
    let Err(err) = switch_profile_build_v2_with(
        &target,
        target.identity(),
        "dev-2026-11-24-abc",
        Some(BuildChoice::Follow(Channel::Dev)),
        hooks,
        || panic!("pack refusal must happen before fetching v2 index"),
        &fetch_release_bytes,
        &attestation::verify_release,
    ) else {
        panic!("expected pack refusal error");
    };
    assert!(err.contains("ordinary profile"), "unexpected error: {err}");
}

#[test]
fn classify_prove_failure_maps_unfit_unproved_and_build_failed_to_holds() {
    let left = vec![
        LeftOut {
            id: "local_a".into(),
            version: "1.0.0".into(),
            why: Why::Unfit("API changed".into()),
            detail: None,
        },
        LeftOut {
            id: "local_b".into(),
            version: "1.0.0".into(),
            why: Why::Unproved("no uses list".into()),
            detail: None,
        },
        LeftOut {
            id: "dep_c".into(),
            version: "1.0.0".into(),
            why: Why::Needs("local_a".into()),
            detail: None,
        },
    ];
    let pre = classify_prove_failure(&left, false, "dev-2026-11-24-abc");
    assert_eq!(pre.len(), 2);
    assert!(matches!(
        &pre[0],
        (id, HeldReason::NoFit { build, detail: Some(d) })
            if id == "local_a" && build == "dev-2026-11-24-abc" && d == "API changed"
    ));
    assert!(matches!(
        &pre[1],
        (id, HeldReason::Unproved { build, detail: Some(d) })
            if id == "local_b" && build == "dev-2026-11-24-abc" && d == "no uses list"
    ));

    let compile_left = vec![LeftOut {
        id: "local_native".into(),
        version: "1.0.0".into(),
        why: Why::DidNotBuild,
        detail: None,
    }];
    let during = classify_prove_failure(&compile_left, true, "dev-2026-11-24-abc");
    assert_eq!(during.len(), 1);
    assert!(matches!(
        &during[0],
        (id, HeldReason::BuildFailed { build })
            if id == "local_native" && build == "dev-2026-11-24-abc"
    ));
}

#[test]
fn collect_rechecked_local_holds_reoffers_matching_local_holds_and_skips_registry_holds() {
    let index: Index = serde_json::from_value(serde_json::json!({
        "schema": 2,
        "serial": 1,
        "generated": "2026-11-24T00:00:00Z",
        "builds": [],
        "categories": [],
        "collections": [],
        "projects": [],
        "revoked": []
    }))
    .unwrap();
    let digest_hex = "11".repeat(32);
    let digest_bytes = [0x11u8; 32];
    let local_hold = Held::new(
        "local_mod".into(),
        "Local Mod".into(),
        digest_bytes,
        (HeldRoot::Native, "local_mod.smod".into()),
        HeldSource::Local {
            version: "1.0.0".into(),
        },
        true,
        HeldReason::BuildFailed {
            build: "dev-2026-11-20-old".into(),
        },
    )
    .unwrap();
    let registry_hold = Held::new(
        "reg_mod".into(),
        "Reg Mod".into(),
        digest_bytes,
        (HeldRoot::Content, "reg_mod.smod".into()),
        HeldSource::Registry {
            project: "reg_mod".into(),
            version: "1.0.0".into(),
            repository: None,
        },
        true,
        HeldReason::NoFit {
            build: "dev-2026-11-20-old".into(),
            detail: None,
        },
    )
    .unwrap();
    let pkg = |id: &str| {
        let manifest: sunrise_launcher_smod::manifest::Manifest = toml::from_str(&format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\napi = \"1\"\n"
        ))
        .unwrap();
        crate::managed_play::ScannedPackage {
            path: PathBuf::from(format!("mods/{id}.smod")),
            directory: false,
            manifest,
        }
    };
    let before = BTreeMap::from([
        (
            "local_mod".into(),
            InstalledV2Mod {
                package: pkg("local_mod"),
                digest: digest_hex.clone(),
                size: 0,
                enabled: false,
                ownership: V2Ownership::Local,
            },
        ),
        (
            "reg_mod".into(),
            InstalledV2Mod {
                package: pkg("reg_mod"),
                digest: digest_hex,
                size: 0,
                enabled: false,
                ownership: V2Ownership::Local,
            },
        ),
    ]);
    let rechecked = collect_rechecked_local_holds(&[local_hold, registry_hold], &before, &index);
    assert_eq!(rechecked, BTreeSet::from(["local_mod".to_owned()]));
}

fn manifest(id: &str, native: bool) -> sunrise_launcher_smod::manifest::Manifest {
    let native = if native {
        format!(
            "[native]\ngame = '26.3'\nsunrise = '{}'\nmixins = '{}'\n",
            "a".repeat(40),
            "b".repeat(40)
        )
    } else {
        String::new()
    };
    toml::from_str(&format!(
        "id = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\napi = \"1\"\n{native}"
    ))
    .unwrap()
}

fn installed(path: PathBuf, id: &str, native: bool, digest: &str, enabled: bool) -> InstalledV2Mod {
    InstalledV2Mod {
        package: crate::managed_play::ScannedPackage {
            path,
            directory: false,
            manifest: manifest(id, native),
        },
        digest: digest.into(),
        size: 0,
        enabled,
        ownership: V2Ownership::Local,
    }
}

fn local_hold(id: &str, enabled_before: bool) -> Held {
    Held::new(
        id.into(),
        id.into(),
        [0x11; 32],
        (HeldRoot::Content, format!("{id}.smod")),
        HeldSource::Local {
            version: "1.0.0".into(),
        },
        enabled_before,
        HeldReason::BuildFailed {
            build: "dev-2026-11-20-old".into(),
        },
    )
    .unwrap()
}

fn no_fit() -> HeldReason {
    HeldReason::NoFit {
        build: "dev-2026-11-24-abc".into(),
        detail: None,
    }
}

#[test]
fn a_mod_held_again_keeps_the_on_state_from_before_its_first_hold() {
    let dir = tempfile::tempdir().unwrap();
    let digest = "11".repeat(32);
    let path = |id: &str| dir.path().join(format!("mods/{id}.smod"));
    // Re-offered after an earlier hold, then failing again: off on disk, wanted on.
    let rechecked = installed(path("rechecked"), "rechecked", false, &digest, false);
    // Turned off by the player before any hold.
    let off = installed(path("off"), "off", false, &digest, false);
    let previous = [local_hold("rechecked", true), local_hold("off", false)];
    let holder = Holder {
        home: dir.path(),
        wanted: previous
            .iter()
            .filter(|hold| hold.enabled_before())
            .map(|hold| hold.id().to_owned())
            .collect(),
    };
    let again = holder.hold("rechecked", &rechecked, no_fit()).unwrap();
    assert!(again.enabled_before());
    assert!(!holder.hold("off", &off, no_fit()).unwrap().enabled_before());
}

#[test]
fn a_held_github_mod_keeps_its_github_source() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let digest = "22".repeat(32);
    let archive = home
        .join(crate::native_mods::INSTALLED)
        .join("from_github.smod");
    fs::create_dir_all(archive.parent().unwrap()).unwrap();
    let receipt = serde_json::json!({
        "id": "from_github",
        "version": "1.0.0",
        "owner": "camp",
        "repo": "from-github",
        "commit": "c".repeat(40),
        "sha256": digest,
        "added_from": "github",
    });
    fs::write(
        crate::github_mods::origin_path(home, "from_github"),
        receipt.to_string(),
    )
    .unwrap();
    let item = installed(archive, "from_github", true, &digest, true);
    let hold = make_v2_hold(home, "from_github", &item, true, no_fit()).unwrap();
    assert_eq!(
        hold.source(),
        &HeldSource::Github {
            owner: "camp".into(),
            repo: "from-github".into(),
            commit: "c".repeat(40),
            version: "1.0.0".into(),
        }
    );

    // A receipt for other bytes is not this archive's.
    let other = installed(
        item.package.path.clone(),
        "from_github",
        true,
        &"33".repeat(32),
        true,
    );
    let hold = make_v2_hold(home, "from_github", &other, true, no_fit()).unwrap();
    assert!(matches!(hold.source(), HeldSource::Local { .. }));
}

#[test]
fn a_mod_held_again_retires_its_earlier_hold() {
    let previous = [
        local_hold("revoked_local", true),
        local_hold("still_held", true),
    ];
    let final_holds = [local_hold("revoked_local", true)];
    let retired = retired_holds(
        BTreeSet::from(["rechecked".to_owned()]),
        &previous,
        &final_holds,
    );
    assert_eq!(
        retired,
        BTreeSet::from(["rechecked".to_owned(), "revoked_local".to_owned()])
    );
    // What publication keeps: the earlier holds not retired, plus today's.
    let mut ids = BTreeSet::new();
    for hold in previous
        .iter()
        .filter(|hold| !retired.contains(hold.id()))
        .chain(&final_holds)
    {
        assert!(ids.insert(hold.id()), "two holds for {}", hold.id());
    }
}

#[test]
fn holding_a_staged_replacement_puts_back_its_archive_row_and_pin() {
    let dir = tempfile::tempdir().unwrap();
    let old_home = dir.path().join("old");
    let stage_home = dir.path().join("stage");
    let rel = PathBuf::from(mod_list::MODS_DIR).join("swapped.smod");
    for home in [&old_home, &stage_home] {
        fs::create_dir_all(home.join(mod_list::MODS_DIR)).unwrap();
    }
    fs::write(old_home.join(&rel), b"old bytes").unwrap();
    fs::write(stage_home.join(&rel), b"new bytes").unwrap();
    let row = |version: &str| serde_json::json!({ "entries": [{ "source": "sunrise", "project": "Ab3dE9xQ", "mod_id": "swapped", "version": version }] });
    let manifest = crate::browser::installed::MANIFEST;
    fs::create_dir_all(old_home.join(manifest).parent().unwrap()).unwrap();
    fs::create_dir_all(stage_home.join(manifest).parent().unwrap()).unwrap();
    fs::write(old_home.join(manifest), row("1.0.0").to_string()).unwrap();
    fs::write(stage_home.join(manifest), row("2.0.0").to_string()).unwrap();

    let before = BTreeMap::from([(
        "swapped".to_owned(),
        installed(
            old_home.join(&rel),
            "swapped",
            false,
            &"11".repeat(32),
            true,
        ),
    )]);
    let original_doc = Document::read(&old_home).unwrap();
    let mut doc = Document::read(&stage_home).unwrap();
    let mut swaps = BTreeMap::from([(
        "swapped".to_owned(),
        StagedSwap {
            project_id: "Ab3dE9xQ".into(),
            archive: stage_home.join(&rel),
        },
    )]);
    let mut staged_ids = BTreeSet::from(["swapped".to_owned()]);
    let pin = |project_id: &str| PendingPin {
        project_id: project_id.into(),
        pin: attestation::PublisherPin {
            owner_id: None,
            repository_id: 1,
            repository_name: "camp/swapped".into(),
            workflow_path: ".github/workflows/release.yml".into(),
        },
        accepted_change: None,
    };
    let mut pins = vec![pin("Ab3dE9xQ"), pin("Other123")];
    let holds = [Held::new(
        "swapped".into(),
        "swapped".into(),
        [0x11; 32],
        (HeldRoot::Content, "swapped.smod".into()),
        HeldSource::Local {
            version: "1.0.0".into(),
        },
        true,
        no_fit(),
    )
    .unwrap()];
    SwapUndo {
        old_home: &old_home,
        stage_home: &stage_home,
        before: &before,
        original_doc: &original_doc,
    }
    .held(&holds, &mut swaps, &mut staged_ids, &mut doc, &mut pins)
    .unwrap();

    assert_eq!(fs::read(stage_home.join(&rel)).unwrap(), b"old bytes");
    assert_eq!(doc.row("swapped").unwrap().unwrap()["version"], "1.0.0");
    assert!(staged_ids.is_empty() && swaps.is_empty());
    assert_eq!(
        pins.iter()
            .map(|p| p.project_id.as_str())
            .collect::<Vec<_>>(),
        ["Other123"]
    );
}

#[test]
fn world_downgrade_question_formats_warning_and_keep_every_mod_still_asks_user() {
    use crate::browser::sunrise::registry_install::SwitchPolicy;
    use crate::worlds::switch::Question;

    let question = SwitchQuestion {
        build: "26.3-0.1.0".into(),
        worlds: Question {
            newer: vec!["Survival".into()],
            ..Question::default()
        },
        held: Vec::new(),
        unproved: Vec::new(),
        reasons: BTreeMap::new(),
        removed: Vec::new(),
        wanted_left_out: Vec::new(),
    };
    assert!(question.needed());
    assert_eq!(SwitchPolicy::KeepEveryMod.answer(&question), None);
    assert_eq!(
        question.world_lines(),
        ["Survival: last played on a newer game."]
    );
}

fn setup_isolated_build(tag: &str, data_version: i32) {
    let base = backend::version_dir(tag);
    fs::create_dir_all(&base).unwrap();
    let mc = GameLine::of_tag(tag)
        .map(|line| line.as_str().to_owned())
        .unwrap_or_else(|| backend::PINNED_GAME.to_owned());
    fs::write(
        base.join("research-lock.json"),
        serde_json::json!({"minecraft": {"version": mc, "client_sha1": "c", "server_sha1": "s"}})
            .to_string(),
    )
    .unwrap();
    fs::write(base.join(".installed"), []).unwrap();
    fs::write(base.join(backend::CLIENT), format!("fixture client {tag}")).unwrap();
    let resources = backend::resources(tag);
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        resources.join("sunrise-resources.json"),
        serde_json::json!({"data_version": data_version}).to_string(),
    )
    .unwrap();
}

fn empty_v2_index(tag: &str) -> Arc<Index> {
    Arc::new(
        serde_json::from_value(serde_json::json!({
            "schema": 2,
            "serial": 1,
            "generated": "2026-12-20T00:00:00Z",
            "builds": [{ "id": tag, "commit": "a".repeat(40) }],
            "categories": [],
            "collections": [],
            "projects": [],
            "revoked": []
        }))
        .unwrap(),
    )
}

fn write_test_world(home: &Path, name: &str, data_version: Option<i32>) -> PathBuf {
    use sunrise_launcher_nbt::{write_named, Limits, NamedTag, Tag};
    let dir = home.join("saves").join(name);
    fs::create_dir_all(&dir).unwrap();
    let mut fields = vec![("LevelName", Tag::String(name.into()))];
    if let Some(dv) = data_version {
        fields.push(("DataVersion", Tag::Int(dv)));
    }
    let raw = write_named(
        &NamedTag {
            name: "".into(),
            tag: Tag::compound([("Data", Tag::compound(fields))]),
        },
        Limits::saved(),
    )
    .unwrap();
    let path = dir.join("level.dat");
    fs::write(&path, raw).unwrap();
    path
}

fn run_isolated_child(env_key: &str, test_name: &str) -> bool {
    if std::env::var_os(env_key).is_some() {
        return true;
    }
    let root = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test_name, "--nocapture"])
        .env(env_key, "1")
        .env("SUNRISE_LAUNCHER_HOME", root.path().join("launcher"))
        .env("SUNRISE_HOME", root.path().join("game"))
        .env(
            "SUNRISE_LAUNCHER_LOCATION_FILE",
            root.path().join("location"),
        )
        .env("SUNRISE_NO_KEYCHAIN", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[test]
fn unplayed_imported_26_3_profile_upgrade_skips_prompt_while_downgrade_prompts() {
    const TEST: &str = "browser::sunrise::registry_install::v2::switch_v2::tests::unplayed_imported_26_3_profile_upgrade_skips_prompt_while_downgrade_prompts";
    if !run_isolated_child("SUNRISE_TEST_UNPLAYED_IMPORTED_SWITCH", TEST) {
        return;
    }
    setup_isolated_build("26.4-0.1.0", 4800);
    let profile = crate::instances::create("Imported", None).unwrap();
    crate::instances::edit(&profile.id, |meta| {
        meta.game_line = GameLine::parse("26.3");
    })
    .unwrap();
    let equal_path = write_test_world(&profile.home, "EqualWorld", Some(4800));
    let missing_path = write_test_world(&profile.home, "MissingWorld", None);
    let equal_before = fs::read(&equal_path).unwrap();
    let missing_before = fs::read(&missing_path).unwrap();
    assert!(crate::managed_play::Active::read_pointer(&profile.home)
        .unwrap()
        .is_none());

    let run_switch =
        |tag: &str, approve: &dyn Fn(&SwitchQuestion) -> Result<SwitchDecision, String>| {
            let inst = crate::instances::find(&profile.id).unwrap();
            let target = Target::of(&inst).unwrap();
            let cancel = Cancellation::default();
            switch_profile_build_v2_with(
                &target,
                target.identity(),
                tag,
                Some(BuildChoice::Follow(Channel::Stable)),
                V2SwitchHooks {
                    switch: SwitchHooks {
                        cancellation: &cancel,
                        progress: &|_| {},
                        approve,
                        at_cutoff: &|| Ok(()),
                    },
                    confirm_publisher_change: None,
                    pin_dir: None,
                    recover_held: false,
                },
                || Ok(empty_v2_index(tag)),
                &fetch_release_bytes,
                &attestation::verify_release,
            )
        };

    let Switched::Changed(active) = run_switch("26.4-0.1.0", &|_| {
        unreachable!("cross-line upgrade must not prompt")
    })
    .unwrap() else {
        panic!("expected upgrade switch to 26.4-0.1.0");
    };
    assert_eq!(active.base(), "26.4-0.1.0");
    assert_eq!(
        crate::instances::find(&profile.id)
            .unwrap()
            .game_line
            .as_str(),
        "26.4"
    );
    assert_eq!(fs::read(&equal_path).unwrap(), equal_before);
    assert_eq!(fs::read(&missing_path).unwrap(), missing_before);

    setup_isolated_build("26.3-0.1.0", 4800);
    let downgrade_check = |decision: SwitchDecision| {
        run_switch("26.3-0.1.0", &|question| {
            assert_eq!(question.worlds.newer, ["EqualWorld", "MissingWorld"]);
            assert!(question.worlds.unknown_order.is_empty(), "{question:?}");
            Ok(decision)
        })
    };
    assert!(matches!(
        downgrade_check(SwitchDecision::Cancel).unwrap(),
        Switched::Stayed
    ));
    assert_eq!(
        crate::managed_play::Active::read_pointer(&profile.home)
            .unwrap()
            .unwrap()
            .base(),
        "26.4-0.1.0"
    );
    assert_eq!(
        crate::instances::find(&profile.id)
            .unwrap()
            .game_line
            .as_str(),
        "26.4"
    );
    assert_eq!(fs::read(&equal_path).unwrap(), equal_before);
    assert_eq!(fs::read(&missing_path).unwrap(), missing_before);

    let Switched::Changed(active) = downgrade_check(SwitchDecision::TurnOff).unwrap() else {
        panic!("expected confirmed downgrade switch to 26.3-0.1.0");
    };
    assert_eq!(active.base(), "26.3-0.1.0");
    assert_eq!(
        crate::instances::find(&profile.id)
            .unwrap()
            .game_line
            .as_str(),
        "26.3"
    );
    assert_eq!(fs::read(&equal_path).unwrap(), equal_before);
    assert_eq!(fs::read(&missing_path).unwrap(), missing_before);
}

#[test]
fn already_selected_choice_save_refreshes_stale_explicit_game_line() {
    const TEST: &str = "browser::sunrise::registry_install::v2::switch_v2::tests::already_selected_choice_save_refreshes_stale_explicit_game_line";
    if !run_isolated_child("SUNRISE_TEST_ALREADY_SELECTED_LINE", TEST) {
        return;
    }
    setup_isolated_build("26.4-0.1.0", 4800);
    let profile = crate::instances::create("Active264", None).unwrap();
    let cancel = Cancellation::default();
    let mut managed = Profile::open_selected(&profile).unwrap();
    managed
        .begin_first(
            || crate::managed_play::FirstBuild::installed("26.4-0.1.0"),
            |_| {},
        )
        .unwrap()
        .commit("26.4-0.1.0", &cancel)
        .unwrap();
    drop(managed);

    crate::instances::edit(&profile.id, |meta| {
        meta.game_line = GameLine::parse("26.3");
        meta.channel = Some(Channel::Nightly);
        meta.version = Some("26.4-0.1.0".into());
    })
    .unwrap();
    let stale = crate::instances::find(&profile.id).unwrap();
    assert_eq!(stale.game_line.as_str(), "26.3");

    let target = Target::of(&stale).unwrap();
    let outcome = switch_profile_build_v2_with(
        &target,
        target.identity(),
        "26.4-0.1.0",
        Some(BuildChoice::Follow(Channel::Stable)),
        V2SwitchHooks {
            switch: SwitchHooks {
                cancellation: &cancel,
                progress: &|_| {},
                approve: &|_| unreachable!("already selected needs no prompt"),
                at_cutoff: &|| Ok(()),
            },
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: false,
        },
        || unreachable!("already selected skips index fetch"),
        &fetch_release_bytes,
        &attestation::verify_release,
    )
    .unwrap();
    assert!(matches!(outcome, Switched::AlreadySelected));
    let refreshed = crate::instances::find(&profile.id).unwrap();
    assert_eq!(refreshed.game_line.as_str(), "26.4");
    assert_eq!(refreshed.channel, Channel::Stable);
    assert_eq!(refreshed.version, None);

    // The free helper shares the same writer and refreshes a stale line too.
    crate::instances::edit(&profile.id, |meta| {
        meta.game_line = GameLine::parse("26.3");
    })
    .unwrap();
    crate::browser::sunrise::registry_install::save_build_choice(
        &profile.id,
        "26.4-0.1.0",
        BuildChoice::Keep,
    )
    .unwrap();
    let kept = crate::instances::find(&profile.id).unwrap();
    assert_eq!(kept.game_line.as_str(), "26.4");
    assert_eq!(kept.version.as_deref(), Some("26.4-0.1.0"));
}

#[test]
fn switch_profile_build_v2_refuses_v3_rollback_and_preserves_profile_and_mods() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    const TEST: &str = "browser::sunrise::registry_install::v2::switch_v2::tests::switch_profile_build_v2_refuses_v3_rollback_and_preserves_profile_and_mods";
    if !run_isolated_child("SUNRISE_TEST_SWITCH_V3_ROLLBACK", TEST) {
        return;
    }

    let spawn_bundle_server = |bundle: Vec<u8>| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    break;
                };
                let mut req = [0u8; 512];
                let _ = stream.read(&mut req);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bundle.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&bundle);
            }
        });
        (addr, stop, handle)
    };

    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/smod/tests/index_v3");
    let key = fs::read_to_string(fixtures.join("test.pub"))
        .unwrap()
        .trim()
        .to_owned();
    let bundle_of = |name: &str| {
        let mut out = fs::read(fixtures.join(format!("{name}.minisig"))).unwrap();
        out.extend_from_slice(&fs::read(fixtures.join(name)).unwrap());
        out
    };
    let now = sunrise_launcher_smod::index_v2::parse_rfc3339_utc("2026-12-21T00:00:00Z").unwrap();

    // Seed durable v3 floor at serial 101.
    let (seed_addr, seed_stop, seed_handle) = spawn_bundle_server(bundle_of("v3-serial-101.json"));
    unsafe {
        std::env::set_var(
            "SUNRISE_MOD_INDEX_V3",
            format!("http://{seed_addr}/v3/index.signed"),
        );
        std::env::set_var(
            "SUNRISE_MOD_INDEX_V2",
            format!("http://{seed_addr}/v2/index.signed"),
        );
    }
    let seeded = catalogue_v2::test_seed_v3_cache_with_keys(&[key.as_str()], now).unwrap();
    assert_eq!(seeded.index.serial, 101);
    seed_stop.store(true, Ordering::Release);
    let _ = std::net::TcpStream::connect(seed_addr);
    seed_handle.join().unwrap();

    // Prepare 26.3 and 26.4 builds + a 26.3 profile with an installed mod archive.
    setup_isolated_build("26.3-0.1.0", 4700);
    setup_isolated_build("26.4-0.1.0", 4800);
    let profile = crate::instances::create("RollbackProfile", None).unwrap();
    let cancel = Cancellation::default();
    let mut managed = Profile::open_selected(&profile).unwrap();
    managed
        .begin_first(
            || crate::managed_play::FirstBuild::installed("26.3-0.1.0"),
            |_| {},
        )
        .unwrap()
        .commit("26.3-0.1.0", &cancel)
        .unwrap();
    drop(managed);

    let mods_dir = profile.home.join("mods");
    fs::create_dir_all(&mods_dir).unwrap();
    let mod_path = mods_dir.join("keep-me.smod");
    let mod_bytes = b"sentinel-installed-mod-bytes";
    fs::write(&mod_path, mod_bytes).unwrap();

    let active_before = crate::managed_play::Active::read_pointer(&profile.home)
        .unwrap()
        .expect("active build pointer");
    assert_eq!(active_before.base(), "26.3-0.1.0");
    let instance_before = crate::instances::find(&profile.id).unwrap();
    assert_eq!(instance_before.game_line.as_str(), "26.3");
    assert_eq!(instance_before.channel, Channel::Stable);
    assert_eq!(instance_before.version, None);

    // Point endpoints at a signed serial-100 rollback server.
    let (rb_addr, rb_stop, rb_handle) = spawn_bundle_server(bundle_of("v3-serial-100.json"));
    unsafe {
        std::env::set_var(
            "SUNRISE_MOD_INDEX_V3",
            format!("http://{rb_addr}/v3/index.signed"),
        );
        std::env::set_var(
            "SUNRISE_MOD_INDEX_V2",
            format!("http://{rb_addr}/v2/index.signed"),
        );
    }

    let target = Target::of(&instance_before).unwrap();
    let Err(err) = switch_profile_build_v2_with(
        &target,
        target.identity(),
        "26.4-0.1.0",
        Some(BuildChoice::Follow(Channel::Stable)),
        V2SwitchHooks {
            switch: SwitchHooks {
                cancellation: &cancel,
                progress: &|_| {},
                approve: &|_| Ok(SwitchDecision::TurnOff),
                at_cutoff: &|| Ok(()),
            },
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: false,
        },
        || {
            catalogue_v2::test_refreshed_change_index_with_keys(&[key.as_str()], now)
                .map(|c| c.index)
                .map_err(|e| e.to_string())
        },
        &fetch_release_bytes,
        &attestation::verify_release,
    ) else {
        panic!("expected v3 rollback error");
    };

    rb_stop.store(true, Ordering::Release);
    let _ = std::net::TcpStream::connect(rb_addr);
    rb_handle.join().unwrap();

    assert!(
        err.contains("100") && err.contains("101"),
        "expected v3 rollback error naming serials 100 and 101, got: {err}"
    );

    // Verify pointer, profile settings, and installed mod are untouched.
    let active_after = crate::managed_play::Active::read_pointer(&profile.home)
        .unwrap()
        .expect("active build pointer still present");
    assert_eq!(active_after.base(), active_before.base());
    assert_eq!(active_after.build_choice(), active_before.build_choice());
    let instance_after = crate::instances::find(&profile.id).unwrap();
    assert_eq!(instance_after.game_line, instance_before.game_line);
    assert_eq!(instance_after.channel, instance_before.channel);
    assert_eq!(instance_after.version, instance_before.version);
    assert_eq!(fs::read(&mod_path).unwrap(), mod_bytes);
}
