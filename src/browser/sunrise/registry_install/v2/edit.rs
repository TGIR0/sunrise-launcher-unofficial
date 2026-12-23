//! Installing and updating v2 projects: the public entry points and the one edit they share.

use super::*;

/// The index a change plans against: the signed one, with this computer's fit checks filling
/// only what it says nothing of.
pub(super) fn local_fit_filled(index: &Index) -> Arc<Index> {
    Arc::new(crate::native_mods::local_fit::filled(index))
}

/// Install one or more schema-2 registry projects (by permanent 8-char project ID) into `instance`.
pub fn install_registry_v2(
    target: &Target,
    identity: Identity,
    requested_projects: Vec<String>,
    options: V2InstallOptions,
    choose: impl FnOnce() -> Result<FirstBuild, String>,
    hooks: V2Hooks<'_>,
) -> Result<InstalledBatch, InstallError> {
    let catalog =
        catalogue_v2::change_index().map_err(|error| InstallError::Unproved(error.to_string()))?;
    install_registry_v2_with(
        V2EditRequest {
            target,
            identity,
            index: local_fit_filled(&catalog.index),
            options,
            transfer: V2Transfer {
                fetch_bytes: &fetch_release_bytes,
                verify_release: &attestation::verify_release,
            },
        },
        requested_projects,
        choose,
        hooks,
    )
}

/// Update installed schema-2 registry mods in `instance`, always preserving each mod's chosen
/// project and respecting `chosen-versions.json` pins during bulk updates.
pub fn update_registry_v2(
    target: &Target,
    identity: Identity,
    requested: UpdateRequest,
    options: V2InstallOptions,
    choose: impl FnOnce() -> Result<FirstBuild, String>,
    hooks: V2Hooks<'_>,
    approve: &dyn Fn(&ChangeImpact) -> bool,
) -> Result<InstalledBatch, InstallError> {
    let catalog =
        catalogue_v2::change_index().map_err(|error| InstallError::Unproved(error.to_string()))?;
    update_registry_v2_with(
        V2EditRequest {
            target,
            identity,
            index: local_fit_filled(&catalog.index),
            options,
            transfer: V2Transfer {
                fetch_bytes: &fetch_release_bytes,
                verify_release: &attestation::verify_release,
            },
        },
        requested,
        choose,
        hooks,
        approve,
    )
}

pub(crate) fn install_registry_v2_with(
    request: V2EditRequest<'_>,
    requested_projects: Vec<String>,
    choose: impl FnOnce() -> Result<FirstBuild, String>,
    hooks: V2Hooks<'_>,
) -> Result<InstalledBatch, InstallError> {
    v2_edit_with(
        request,
        V2Action::Install(requested_projects),
        choose,
        hooks,
    )
}

pub(crate) fn update_registry_v2_with(
    request: V2EditRequest<'_>,
    requested: UpdateRequest,
    choose: impl FnOnce() -> Result<FirstBuild, String>,
    hooks: V2Hooks<'_>,
    approve: &dyn Fn(&ChangeImpact) -> bool,
) -> Result<InstalledBatch, InstallError> {
    v2_edit_with(request, V2Action::Update(requested, approve), choose, hooks)
}

enum V2Action<'a> {
    Install(Vec<String>),
    Update(UpdateRequest, &'a dyn Fn(&ChangeImpact) -> bool),
}

fn v2_edit_with(
    request: V2EditRequest<'_>,
    action: V2Action<'_>,
    choose: impl FnOnce() -> Result<FirstBuild, String>,
    hooks: V2Hooks<'_>,
) -> Result<InstalledBatch, InstallError> {
    let V2EditRequest {
        target,
        identity,
        index,
        mut options,
        transfer,
    } = request;
    options
        .jar_cache
        .get_or_insert_with(|| target.home().join("jars"));
    if target.is_pack() {
        return Err(InstallError::Refused(
            tr("No registry mods to install in this profile.").into(),
        ));
    }
    (hooks.install.progress)(InstallProgress::Checking);
    if matches!(&action, V2Action::Install(ids) if ids.is_empty()) {
        return Err(InstallError::Cancelled);
    }

    let mut profile =
        Profile::open_for(target.home(), None, Some(identity)).map_err(String::from)?;
    let mut edit = profile.begin_edit(choose, |f| {
        (hooks.install.progress)(InstallProgress::Downloading(f))
    })?;
    // The game build is in: say the checks that follow, not its last percentage.
    (hooks.install.progress)(InstallProgress::Checking);
    let base_build = edit.base().to_owned();
    let default_cancelled = native_mods::Cancellation::default();
    let cancelled = hooks.install.cancellation.unwrap_or(&default_cancelled);
    let old = edit.candidate()?;
    let before = inventory_v2(old.path(), &index)?;
    let chosen_pins = chosen(target.home());

    let plan = match &action {
        V2Action::Install(projects) => plan_v2_install(
            &index,
            &base_build,
            projects,
            &before,
            &chosen_pins,
            &options,
            hooks.choose_provider,
        )?,
        V2Action::Update(request, _) => plan_v2_update(
            &index,
            &base_build,
            request,
            &before,
            &chosen_pins,
            &options,
            hooks.choose_provider,
        )?,
    };
    if plan.steps.is_empty() {
        return Ok(InstalledBatch::default());
    }

    let pin_dir = options.pin_dir.clone().unwrap_or_else(backend::data_dir);
    let next = edit.candidate()?;
    let mut doc = Document::read(next.path())?;
    let mut entries: BTreeMap<String, installed::Entry> = BTreeMap::new();
    let mut pending_pins: Vec<PendingPin> = Vec::new();
    let mut native = false;
    let mut replacements: Vec<(String, String)> = Vec::new();
    let mut retired_holds: BTreeSet<String> = BTreeSet::new();

    for (slot_idx, step) in plan.steps.iter().enumerate() {
        (hooks.install.progress)(InstallProgress::Downloading(
            slot_idx as f32 / plan.steps.len().max(1) as f32,
        ));
        let (mut entry, pin) = stage_and_verify_v2_release(
            &index,
            next.path(),
            step,
            &pin_dir,
            &options.accepted_publisher_changes,
            hooks.confirm_publisher_change,
            transfer,
        )?;
        // Preserve player-owned dependency flag if previously explicitly installed.
        if let Ok(Some(prev_row)) = doc.row(&step.mod_id) {
            if prev_row["dependency"].as_bool() == Some(false) {
                entry.dependency = false;
            }
        }
        // Check active Switch hold authority before replacing a held archive.
        if let Some(held) = edit.held(&step.mod_id) {
            let can_replace = matches!(action, V2Action::Update(..))
                && before.get(&step.mod_id).is_some_and(|prev| {
                    prev.ownership.is_owned()
                        && matches!(held.source(), managed_play::HeldSource::Registry { .. })
                        && prev.digest.eq_ignore_ascii_case(&{
                            let d = sha2::digest::Output::<sha2::Sha256>::from(*held.digest());
                            format!("{d:x}")
                        })
                });
            if !can_replace {
                return Err(held_change_refusal(&step.mod_id));
            }
            retired_holds.insert(step.mod_id.clone());
        }
        doc.replace(&entry)?;
        mod_list::set_enabled(next.path(), &step.mod_id, true)?;
        native |= step.kind == V2Kind::NativeMod;
        if let Some(prev) = before.get(&step.mod_id) {
            replacements.push((prev.package.manifest.name.clone(), step.mod_id.clone()));
        }
        entries.insert(step.mod_id.clone(), entry);
        pending_pins.push(pin);
    }
    doc.write(next.path())?;
    // The releases are in: what follows checks them and fetches their original jars, so it says
    // so rather than staying on the last download's percentage (sunrise-org/sunrise-launcher#376).
    (hooks.install.progress)(InstallProgress::Checking);

    // Check enabled manifests and v2 revocations on the staged candidate before any build.
    check_staged_v2_candidate(next.path(), &index, |id| entries.contains_key(id))?;

    // A reviewed registry release asks nothing before its build: its attestation and the
    // signed index were verified while it was fetched and staged above.
    if native {
        if let Some(error) = native_mods::known_host_block(Some(&base_build)) {
            return Err(InstallError::Host(error));
        }
        cancelled.check().map_err(InstallError::Unproved)?;
    }

    // Every original jar the new set of registry mods lists is in this profile's cache (the game
    // reads `<home>/jars`) before anything is published; a jar Modrinth no longer has fails the
    // edit here.
    let staged = inventory_v2(next.path(), &index)?;
    let listed = collect_jar_requirements(
        staged
            .values()
            .filter(|item| item.enabled && item.ownership.is_owned())
            .map(|item| {
                (
                    item.package.manifest.id.as_str(),
                    item.package.manifest.jar.as_slice(),
                )
            }),
    )
    .map_err(|error| InstallError::Refused(jars::LaunchError::Conflict(error).to_string()))?;
    jars::fetch_listed(target.home(), &listed)
        .map_err(|error| InstallError::Download(error.to_string()))?;

    (hooks.install.progress)(InstallProgress::Preparing);
    edit.prepare_first(&super::preparation_line(hooks.install.progress))
        .map_err(InstallError::Unproved)?;
    let proof = match prove_edit(&edit, next.path(), target, cancelled, &hooks.install) {
        Ok(proof) => proof,
        Err(native_mods::Failed::Mods {
            left,
            error,
            compiling: false,
            ..
        }) => {
            for failed in &left {
                if matches!(failed.why, native_mods::Why::Unfit(_)) {
                    if let Some(step) = plan.steps.iter().find(|step| {
                        step.kind == V2Kind::NativeMod
                            && step.mod_id == failed.id
                            && step.version == failed.version
                    }) {
                        remember_unfit_sha256(&base_build, &step.sha256);
                    }
                }
            }
            return Err(InstallError::Unproved(error));
        }
        Err(_) if cancelled.is_stopped() => return Err(InstallError::Cancelled),
        Err(error) => return Err(InstallError::Unproved(error.to_string())),
    };

    // World impact review for updates (or guard against unexpected replacements on Install).
    let (suspect, reviewed_worlds) = match &action {
        V2Action::Install(_) => {
            // A dependency that replaces an installed mod may drop what saved worlds use.
            let suspect = if replacements.is_empty() {
                crate::worlds::SuspectMods::new()
            } else {
                crate::worlds::unproved_mod_effects(
                    old.path(),
                    edit.current(),
                    next.path(),
                    edit.current(),
                    replacements.iter().map(|(_, id)| id.as_str()),
                )?
            };
            let reviewed = guard_replacements(
                target.home(),
                &suspect,
                replacements.iter().map(|(name, _)| name.as_str()),
            )?;
            (suspect, reviewed)
        }
        V2Action::Update(_, approve) => {
            let old_packages: Vec<&ScannedPackage> = entries
                .keys()
                .filter_map(|id| before.get(id).map(|m| &m.package))
                .collect();
            let (suspect, unchecked) = mutations::update_worlds(next.path(), old_packages)?;
            let reviewed_updates: Vec<mutations::ReviewedUpdate> = entries
                .iter()
                .map(|(id, entry)| mutations::ReviewedUpdate {
                    name: entry.title.clone(),
                    installed: before.get(id).map(|p| p.package.manifest.version.clone()),
                    replacement: entry.version.clone(),
                })
                .collect();
            let impact = ChangeImpact::read(
                target.home(),
                mutations::Change::Update(reviewed_updates),
                &suspect,
            )?
            .with_unchecked_update(unchecked);
            if !approve(&impact) {
                return Err(InstallError::Cancelled);
            }
            (suspect, impact.into_evidence())
        }
    };

    edit.authorize_initial_worlds(target.game_line())
        .map_err(|error| InstallError::Refused(error.into()))?;

    (hooks.install.progress)(InstallProgress::Publishing);
    cancelled.check().map_err(|_| InstallError::Cancelled)?;
    // Persist verified publisher pins before publishing so a pin-store failure aborts cleanly.
    commit_pending_pins(&pin_dir, &pending_pins).map_err(InstallError::Unproved)?;
    let initial_fence_held = edit.holds_world_locks_on_publish();
    let authorize = || {
        mutations::authorize_worlds(
            target.home(),
            initial_fence_held,
            &suspect,
            &reviewed_worlds,
        )
        .map_err(String::from)
    };
    edit.publish_install(proof, cancelled, &retired_holds, authorize)?;

    let mut result = InstalledBatch::default();
    for (id, entry) in entries {
        if let Some(previous) = before.get(&id) {
            result
                .updated
                .push((previous.package.manifest.version.clone(), entry));
        } else {
            result.added.push(entry);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod initial_world_fence_tests {
    use super::*;
    use std::process::Command;
    use sunrise_launcher_nbt::{write_named, Limits, NamedTag, Tag};
    use sunrise_launcher_smod::{index_v2, Package};

    fn fetch_local(url: &str, _max: u64) -> Result<Vec<u8>, String> {
        if url.ends_with(".sigstore.json") {
            return Ok(b"{}".to_vec());
        }
        fs::read(url.strip_prefix("file://").unwrap()).map_err(|e| e.to_string())
    }

    fn verify_local(
        _bundle: &[u8],
        _digest: [u8; 32],
        expected: &attestation::ExpectedRelease<'_>,
    ) -> Result<attestation::VerifiedRelease, attestation::Error> {
        attestation::check_release_policy(
            attestation::Attested {
                repository_id: expected.repository_id,
                owner_id: expected.repository_id,
                repository_name: "fixture/mod".into(),
                signer_workflow_ref: expected.workflow.into(),
                source_ref: "refs/tags/v1.0.0".into(),
                source_commit: "c".repeat(40),
                predicate_type: "https://slsa.dev/provenance/v1".into(),
            },
            expected,
        )
    }

    #[test]
    fn first_mod_install_enforces_initial_world_fence_and_allows_same_line_play() {
        const CHILD: &str = "SUNRISE_TEST_FIRST_MOD_WORLD_FENCE";
        const TEST: &str = "browser::sunrise::registry_install::v2::edit::initial_world_fence_tests::first_mod_install_enforces_initial_world_fence_and_allows_same_line_play";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, "1")
                .env("SUNRISE_LAUNCHER_HOME", root.path().join("launcher"))
                .env("SUNRISE_HOME", root.path().join("game"))
                .env(
                    "SUNRISE_LAUNCHER_LOCATION_FILE",
                    root.path().join("location"),
                )
                .env("SUNRISE_NO_KEYCHAIN", "1")
                .env("SUNRISE_LAUNCHER_DEVELOPER_OFFLINE", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("test result: ok. 1 passed;"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let seed_build = |tag: &str, mc: &str, data_version: i32| {
            let dir = backend::version_dir(tag);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("research-lock.json"),
                format!(
                    r#"{{"minecraft":{{"version":"{mc}","client_sha1":"c","server_sha1":"s"}}}}"#
                ),
            )
            .unwrap();
            fs::write(dir.join(".installed"), []).unwrap();
            fs::write(dir.join(backend::CLIENT), format!("client {tag}")).unwrap();
            let resources = backend::resources(tag);
            fs::create_dir_all(&resources).unwrap();
            fs::write(
                resources.join("sunrise-resources.json"),
                format!(r#"{{"data_version":{data_version}}}"#),
            )
            .unwrap();
        };
        seed_build("26.3-0.1.0", "26.3", 4700);
        seed_build("26.4-0.1.0", "26.4", 4800);

        let make_profile = |name: &str, line: &str, world: &str, dv: i32| {
            let profile = crate::instances::create(name, None).unwrap();
            crate::instances::edit(&profile.id, |meta| {
                meta.game_line = sunrise_launcher_domain::GameLine::parse(line);
            })
            .unwrap();
            let save = profile.home.join("saves").join(world);
            fs::create_dir_all(&save).unwrap();
            let level = write_named(
                &NamedTag {
                    name: "".into(),
                    tag: Tag::compound([(
                        "Data",
                        Tag::compound([
                            ("LevelName", Tag::String(world.into())),
                            ("DataVersion", Tag::Int(dv)),
                        ]),
                    )]),
                },
                Limits::saved(),
            )
            .unwrap();
            fs::write(save.join("level.dat"), &level).unwrap();
            crate::instances::find(&profile.id).unwrap()
        };

        let scratch = tempfile::tempdir().unwrap();
        let manifest = format!(
            "id='lantern'\nname='Lanterns'\nversion='1.0.0'\napi='{}'\nside='both'\ncapabilities=['registries']\n",
            sunrise_launcher_smod::manifest::API
        );
        let bytes = Package::write_files(&manifest, &[]).unwrap();
        let archive = scratch.path().join("lantern-1.0.0.smod");
        fs::write(&archive, &bytes).unwrap();
        let workflow = format!(
            "{}@refs/tags/release-v1",
            attestation::RELEASE_WORKFLOW_PATH
        );
        let make_index = |base: &str| {
            Arc::new(index_v2::Index {
                schema: index_v2::SCHEMA,
                serial: 1,
                generated: "2026-12-20T00:00:00Z".into(),
                builds: vec![index_v2::Build {
                    id: base.into(),
                    commit: "a".repeat(40),
                    game: None,
                }],
                categories: Vec::new(),
                projects: vec![index_v2::Project {
                    id: "lantern0".into(),
                    slug: "lantern".into(),
                    mod_id: "lantern".into(),
                    kind: V2Kind::Mod,
                    name: "Lanterns".into(),
                    summary: "Test".into(),
                    description: String::new(),
                    authors: vec!["tester".into()],
                    owners: vec!["tester".into()],
                    license: "MIT".into(),
                    homepage: None,
                    issues: None,
                    source: None,
                    icon: format!("pages/lantern0/{}.png", "0".repeat(64)),
                    screenshots: Vec::new(),
                    categories: Vec::new(),
                    repository: index_v2::Repository {
                        id: 1001,
                        name: "fixture/mod".into(),
                        path: ".".into(),
                    },
                    workflow: attestation::RELEASE_WORKFLOW_PATH.into(),
                    releases: vec![index_v2::Release {
                        version: "1.0.0".into(),
                        published: "2026-12-20".into(),
                        sunrise: base.into(),
                        workflow: workflow.clone(),
                        repository: None,
                        fits: vec![base.into()],
                        does_not_fit: Vec::new(),
                        jar_unavailable: Vec::new(),
                        dependency_unavailable: Vec::new(),
                        file: index_v2::File {
                            url: format!("file://{}", archive.display()),
                            size: bytes.len() as u64,
                            sha256: sunrise_launcher_smod::index::sha256(&bytes),
                            attestation: format!("file://{}.sigstore.json", archive.display()),
                        },
                        dependencies: Vec::new(),
                    }],
                }],
                revoked: Vec::new(),
                collections: Vec::new(),
            })
        };

        let install_on = |instance: &crate::instances::Instance, base: &str| {
            let target = Target::of(instance).unwrap();
            let request = V2EditRequest {
                target: &target,
                identity: target.identity(),
                index: make_index(base),
                options: V2InstallOptions::default(),
                transfer: V2Transfer {
                    fetch_bytes: &fetch_local,
                    verify_release: &verify_local,
                },
            };
            let hooks = V2Hooks {
                install: InstallHooks {
                    progress: &|_| {},
                    continue_after_failure: &|_| false,
                    cancellation: None,
                },
                choose_provider: None,
                confirm_publisher_change: None,
            };
            install_registry_v2_with(
                request,
                vec!["lantern0".into()],
                || FirstBuild::installed(base),
                hooks,
            )
        };
        let play_on = |instance: &crate::instances::Instance, base: &str, stop: Option<&str>| {
            managed_play::Client {
                instance,
                accepted_account: Some("fixture"),
                explicit_account: false,
                piped: false,
                registry: || None,
            }
            .start(
                || FirstBuild::installed(base),
                |_| match stop {
                    Some(msg) => Err(msg.into()),
                    None => unreachable!("cross-line Play must remain blocked"),
                },
                |_| unreachable!(),
                &native_mods::Cancellation::default(),
                |_| {},
            )
        };

        let inst_264 = make_profile("Unplayed264", "26.4", "Vanilla264", 4800);
        let Err(InstallError::Refused(msg)) = install_on(&inst_264, "26.3-0.1.0") else {
            panic!("expected downgrade first mod install refusal");
        };
        assert!(
            msg.contains("last played on a newer game") && msg.contains("Vanilla264"),
            "{msg}"
        );
        assert!(managed_play::Active::read_pointer(&inst_264.home)
            .unwrap()
            .is_none());

        let play_downgrade = play_on(&inst_264, "26.3-0.1.0", None);
        assert!(
            matches!(play_downgrade, Err(managed_play::StartError::Other(ref m)) if m.contains("last played on a newer game"))
        );

        let installed_264 = install_on(&inst_264, "26.4-0.1.0").unwrap();
        assert_eq!(installed_264.added.len(), 1);
        assert_eq!(
            managed_play::Active::read_pointer(&inst_264.home)
                .unwrap()
                .expect("same-line first mod install commits active pointer")
                .base(),
            "26.4-0.1.0"
        );
        let play_264 = play_on(
            &inst_264,
            "26.4-0.1.0",
            Some("reached-launch-after-mod-install"),
        );
        assert!(
            matches!(play_264.err(), Some(managed_play::StartError::Other(ref m)) if m == "reached-launch-after-mod-install")
        );

        let inst_263 = make_profile("Unplayed263", "26.3", "Vanilla263", 4700);
        let installed_263 = install_on(&inst_263, "26.4-0.1.0").unwrap();
        assert_eq!(installed_263.added.len(), 1);
        assert_eq!(
            managed_play::Active::read_pointer(&inst_263.home)
                .unwrap()
                .expect("upgrade first mod install commits active pointer")
                .base(),
            "26.4-0.1.0"
        );
        let play_upgrade = play_on(
            &inst_263,
            "26.4-0.1.0",
            Some("reached-launch-after-upgrade"),
        );
        assert!(
            matches!(play_upgrade.err(), Some(managed_play::StartError::Other(ref m)) if m == "reached-launch-after-upgrade")
        );
    }

    #[test]
    fn first_play_allows_modded_save_on_exact_stable_build_and_unplayed_mod_removal_succeeds() {
        const CHILD: &str = "SUNRISE_TEST_STABLE_MODDED_SAVE_AND_SINGLE_LOCK";
        const TEST: &str = "browser::sunrise::registry_install::v2::edit::initial_world_fence_tests::first_play_allows_modded_save_on_exact_stable_build_and_unplayed_mod_removal_succeeds";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, "1")
                .env("SUNRISE_LAUNCHER_HOME", root.path().join("launcher"))
                .env("SUNRISE_HOME", root.path().join("game"))
                .env(
                    "SUNRISE_LAUNCHER_LOCATION_FILE",
                    root.path().join("location"),
                )
                .env("SUNRISE_NO_KEYCHAIN", "1")
                .env("SUNRISE_LAUNCHER_DEVELOPER_OFFLINE", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("test result: ok. 1 passed;"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let stable_commit = "a".repeat(40);
        let seed_build = |tag: &str, mc: &str, data_version: i32, commit: &str| {
            let dir = backend::version_dir(tag);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("research-lock.json"),
                format!(
                    r#"{{"minecraft":{{"version":"{mc}","client_sha1":"c","server_sha1":"s"}}}}"#
                ),
            )
            .unwrap();
            fs::write(
                dir.join(sunrise_launcher_release_verify::RELEASE_FILE),
                serde_json::json!({
                    "contract": 1,
                    "launcher_min": "1.0.0",
                    "channel": "stable",
                    "build": tag,
                    "commit": commit,
                    "version_id": mc
                })
                .to_string(),
            )
            .unwrap();
            fs::write(dir.join(".installed"), []).unwrap();
            fs::write(dir.join(backend::CLIENT), format!("client {tag}")).unwrap();
            let resources = backend::resources(tag);
            fs::create_dir_all(&resources).unwrap();
            fs::write(
                resources.join("sunrise-resources.json"),
                format!(r#"{{"data_version":{data_version}}}"#),
            )
            .unwrap();
        };
        seed_build("26.3-0.1.0", "26.3", 4700, &stable_commit);
        seed_build("26.4-0.1.0", "26.4", 4800, &"b".repeat(40));

        let write_modded_save = |home: &Path, name: &str, commit: &str| {
            let save = home.join("saves").join(name);
            fs::create_dir_all(&save).unwrap();
            let level = write_named(
                &NamedTag {
                    name: "".into(),
                    tag: Tag::compound([
                        (
                            "Data",
                            Tag::compound([
                                ("LevelName", Tag::String(name.into())),
                                ("DataVersion", Tag::Int(4700)),
                            ]),
                        ),
                        (
                            "sunrise",
                            Tag::compound([
                                ("LastSavedCommit", Tag::String(commit.into())),
                                (
                                    "ContentModList",
                                    Tag::List(vec![Tag::compound([
                                        ("ModId", Tag::String("lantern".into())),
                                        ("ModVersion", Tag::String("1.0.0".into())),
                                    ])]),
                                ),
                            ]),
                        ),
                    ]),
                },
                Limits::saved(),
            )
            .unwrap();
            fs::write(save.join("level.dat"), &level).unwrap();
        };

        // Part 1: First Play on 26.3-0.1.0 succeeds for a modded save matching its Stable commit.
        let play_profile = crate::instances::create("StableModded263", None).unwrap();
        crate::instances::edit(&play_profile.id, |meta| {
            meta.game_line = sunrise_launcher_domain::GameLine::parse("26.3");
        })
        .unwrap();
        write_modded_save(&play_profile.home, "Modded263", &stable_commit);
        let play_instance = crate::instances::find(&play_profile.id).unwrap();
        let play_result = managed_play::Client {
            instance: &play_instance,
            accepted_account: Some("fixture"),
            explicit_account: false,
            piped: false,
            registry: || None,
        }
        .start(
            || FirstBuild::installed("26.3-0.1.0"),
            |_| Err("reached-launch-modded-stable".into()),
            |_| unreachable!(),
            &native_mods::Cancellation::default(),
            |_| {},
        );
        assert!(
            matches!(play_result.err(), Some(managed_play::StartError::Other(ref m)) if m == "reached-launch-modded-stable")
        );

        let manifest = format!(
            "id='lantern'\nname='Lanterns'\nversion='1.0.0'\napi='{}'\nside='both'\ncapabilities=['registries']\n",
            sunrise_launcher_smod::manifest::API
        );
        let bytes = Package::write_files(&manifest, &[]).unwrap();
        let seed_unplayed_modded = |name: &str, save_name: &str| {
            let profile = crate::instances::create(name, None).unwrap();
            crate::instances::edit(&profile.id, |meta| {
                meta.game_line = sunrise_launcher_domain::GameLine::parse("26.3");
            })
            .unwrap();
            write_modded_save(&profile.home, save_name, &stable_commit);
            let mods_dir = profile.home.join(mod_list::MODS_DIR);
            fs::create_dir_all(&mods_dir).unwrap();
            fs::write(mods_dir.join("lantern-1.0.0.smod"), &bytes).unwrap();
            mod_list::set_enabled(&profile.home, "lantern", true).unwrap();
            crate::instances::find(&profile.id).unwrap()
        };
        let remove_lantern = |instance: &crate::instances::Instance| {
            let target = Target::of(instance).unwrap();
            let hooks = InstallHooks {
                progress: &|_| {},
                continue_after_failure: &|_| false,
                cancellation: None,
            };
            let saw_world_impact = std::cell::Cell::new(false);
            let removed = mutations::remove_mods(
                &target,
                target.identity(),
                &["lantern".into()],
                || FirstBuild::installed("26.3-0.1.0"),
                hooks,
                &|impact| {
                    saw_world_impact.set(impact.risks_worlds());
                    true
                },
            )
            .unwrap();
            assert!(saw_world_impact.get());
            assert_eq!(removed.len(), 1);
            assert!(!instance
                .home
                .join(mod_list::MODS_DIR)
                .join("lantern-1.0.0.smod")
                .exists());
            assert_eq!(
                managed_play::Active::read_pointer(&instance.home)
                    .unwrap()
                    .expect("removal publishes active pointer")
                    .base(),
                "26.3-0.1.0"
            );
        };

        // Part 2: Removing an existing mod on an unplayed profile with a real save holds one lock.
        let edit_instance = seed_unplayed_modded("UnplayedRemove263", "ModdedRemove263");
        remove_lantern(&edit_instance);

        // Part 3 (F88): With working sunrise-resources.json moved aside, removal uses sealed Resources.
        let working_manifest = backend::resources("26.3-0.1.0").join("sunrise-resources.json");
        let moved_manifest = backend::resources("26.3-0.1.0").join("sunrise-resources.json.bak");
        fs::rename(&working_manifest, &moved_manifest).unwrap();
        assert!(!working_manifest.exists());
        let sealed_instance =
            seed_unplayed_modded("UnplayedRemoveSealed263", "ModdedRemoveSealed263");
        remove_lantern(&sealed_instance);
    }
}
