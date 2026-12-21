//! Switch a played profile to another exact build, as Update game does: the build it lands on,
//! what it saves about following, and what a cancelled or failed switch leaves.
use super::*;
use crate::managed_play::Active;

const NEXT: &str = "developer-next";

/// Another installed and prepared build, beside the fixture's own.
fn next_build() {
    let base = backend::version_dir(NEXT);
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join(".installed"), []).unwrap();
    fs::write(base.join(backend::CLIENT), b"fixture next client").unwrap();
    fs::write(
        base.join("developer.json"),
        json!({"revision": "a".repeat(40)}).to_string(),
    )
    .unwrap();
    let resources = backend::resources(NEXT);
    fs::create_dir_all(&resources).unwrap();
    fs::write(resources.join("sunrise-resources.json"), b"{}").unwrap();
}

fn switch(
    fixture: &Fixture,
    choice: Option<BuildChoice>,
    cancellation: &native_mods::Cancellation,
    progress: &dyn Fn(InstallProgress),
    index: Result<Arc<index_v2::Index>, String>,
) -> Result<Switched, String> {
    let target = Target::of(&fixture.instance).unwrap();
    v2::switch_profile_build_v2_with(
        &target,
        target.identity(),
        NEXT,
        choice,
        v2::V2SwitchHooks {
            switch: SwitchHooks {
                cancellation,
                progress,
                approve: &|_| Ok(SwitchDecision::Cancel),
                at_cutoff: &|| Ok(()),
            },
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: false,
        },
        || index,
        &fetch_fixture,
        &verify_fixture,
    )
}

fn played_base(fixture: &Fixture) -> String {
    Active::read_pointer(fixture.home())
        .unwrap()
        .expect("a played profile")
        .base()
        .to_owned()
}

fn saved_pin(fixture: &Fixture) -> Option<String> {
    crate::instances::list()
        .into_iter()
        .find(|instance| instance.id == fixture.instance.id)
        .unwrap()
        .version
}

#[test]
fn update_game_lands_on_the_exact_build_and_a_following_profile_keeps_following() {
    Fixture::run(
        concat!(
            module_path!(),
            "::update_game_lands_on_the_exact_build_and_a_following_profile_keeps_following"
        ),
        |mut fixture| {
            fixture.project("lantern", "Lanterns", V2Kind::Mod);
            fixture.release("lantern", "1.0.0", "", &[(AMBER, EARLIER_BLOCK)]);
            fixture.install(&["lantern"]);
            next_build();
            assert_eq!(played_base(&fixture), BUILD);
            assert_eq!(saved_pin(&fixture), None, "the profile follows its channel");
            let index = fixture.index_for(NEXT);
            let Switched::Changed(active) = switch(
                &fixture,
                None,
                &native_mods::Cancellation::default(),
                &|_| {},
                Ok(index),
            )
            .unwrap() else {
                panic!("expected the switch to change the profile")
            };
            assert_eq!(active.base(), NEXT);
            assert_eq!(
                played_base(&fixture),
                NEXT,
                "the exact build is the one played"
            );
            assert_eq!(
                saved_pin(&fixture),
                None,
                "still following: no pin was saved"
            );
            assert!(mod_list::is_enabled(fixture.home(), "lantern"));
        },
    );
}

#[test]
fn update_game_keeps_a_pinned_profile_on_the_new_build() {
    Fixture::run(
        concat!(
            module_path!(),
            "::update_game_keeps_a_pinned_profile_on_the_new_build"
        ),
        |mut fixture| {
            fixture.project("lantern", "Lanterns", V2Kind::Mod);
            fixture.release("lantern", "1.0.0", "", &[(AMBER, EARLIER_BLOCK)]);
            fixture.install(&["lantern"]);
            next_build();
            let index = fixture.index_for(NEXT);
            switch(
                &fixture,
                Some(BuildChoice::Keep),
                &native_mods::Cancellation::default(),
                &|_| {},
                Ok(index),
            )
            .unwrap();
            assert_eq!(played_base(&fixture), NEXT);
            assert_eq!(saved_pin(&fixture).as_deref(), Some(NEXT));
        },
    );
}

#[test]
fn a_cancelled_or_failed_update_leaves_the_old_build_played() {
    Fixture::run(
        concat!(
            module_path!(),
            "::a_cancelled_or_failed_update_leaves_the_old_build_played"
        ),
        |mut fixture| {
            fixture.project("lantern", "Lanterns", V2Kind::Mod);
            fixture.release("lantern", "1.0.0", "", &[(AMBER, EARLIER_BLOCK)]);
            fixture.install(&["lantern"]);
            next_build();
            let before = fixture.snapshot(&[LANTERN]);
            // Cancelled before it starts, and from its first step on.
            let stopped = native_mods::Cancellation::default();
            stopped.stop();
            let index = fixture.index_for(NEXT);
            assert!(switch(&fixture, None, &stopped, &|_| {}, Ok(index.clone())).is_err());
            let later = native_mods::Cancellation::default();
            let outcome = switch(&fixture, None, &later, &|_| later.stop(), Ok(index));
            assert!(
                outcome.is_err() || matches!(outcome, Ok(Switched::Stayed)),
                "{:?}",
                outcome.map(|_| ())
            );
            // Failed: the signed index can't be read.
            assert!(switch(
                &fixture,
                None,
                &native_mods::Cancellation::default(),
                &|_| {},
                Err("offline".into()),
            )
            .is_err());
            assert_eq!(
                played_base(&fixture),
                BUILD,
                "the old build is still played"
            );
            assert_eq!(saved_pin(&fixture), None);
            assert_eq!(
                fixture.snapshot(&[LANTERN]),
                before,
                "the profile is as it was"
            );
        },
    );
}

/// Another installed build whose prepared files the next build can reuse.
const DONOR: &str = "developer-donor";

/// Gives a donor build and the next one what `reuse_prepared` needs to find them compatible (as
/// `backend`'s own reuse test does): the same Minecraft pins and preparer, and prepared output
/// on the donor only. The next build is installed, not prepared. The build the profile plays is
/// left as it was played.
fn compatible_unprepared_next() {
    let oracle = "mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaHeightmapOracle.java";
    let collision = "mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaCollisionOracle.java";
    let base = backend::version_dir(NEXT);
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join(".installed"), []).unwrap();
    fs::write(base.join(backend::CLIENT), b"fixture next client").unwrap();
    fs::write(
        base.join("developer.json"),
        json!({"revision": "a".repeat(40)}).to_string(),
    )
    .unwrap();
    let donor = backend::version_dir(DONOR);
    fs::create_dir_all(&donor).unwrap();
    fs::write(donor.join(".installed"), []).unwrap();
    fs::write(donor.join(backend::CLIENT), b"fixture donor client").unwrap();
    for tag in [DONOR, NEXT] {
        let root = backend::version_dir(tag);
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "research-lock.json",
            &json!({"minecraft": {"version": backend::PINNED_GAME, "client_sha1": "c", "server_sha1": "s"}})
                .to_string(),
        );
        write("tools/prepare_native_client.py", "schema 7");
        write(oracle, "heightmap");
        write(collision, "collision");
    }
    let resources = backend::resources(DONOR);
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        resources.join("sunrise-resources.json"),
        json!({"schema": 7, "collision_exporters_sha256": {collision: "x"}}).to_string(),
    )
    .unwrap();
    fs::create_dir_all(resources.join("worldgen")).unwrap();
    fs::write(resources.join("worldgen/biomes.json"), "{}").unwrap();
}

/// The next build is prepared by the install's own step (another build's prepared files,
/// copied), not by the fixture, and Update game's switch then lands on it (review of #615).
#[test]
fn an_installs_own_steps_prepare_the_build_the_switch_then_lands_on() {
    Fixture::run(
        concat!(
            module_path!(),
            "::an_installs_own_steps_prepare_the_build_the_switch_then_lands_on"
        ),
        |mut fixture| {
            fixture.project("lantern", "Lanterns", V2Kind::Mod);
            fixture.release("lantern", "1.0.0", "", &[(AMBER, EARLIER_BLOCK)]);
            fixture.install(&["lantern"]);
            compatible_unprepared_next();
            assert!(
                !backend::check_prepared(NEXT),
                "the next build starts unprepared"
            );
            backend::reuse_prepared_for(NEXT);
            // The answer above is cached; ask again as the window does after an install.
            backend::forget_prepared();
            assert!(
                backend::check_prepared(NEXT),
                "the install's step prepared it from the donor's files"
            );
            let index = fixture.index_for(NEXT);
            let switched = switch(
                &fixture,
                None,
                &native_mods::Cancellation::default(),
                &|_| {},
                Ok(index),
            )
            .unwrap_or_else(|error| panic!("the switch to the prepared build failed: {error}"));
            let Switched::Changed(active) = switched else {
                panic!("expected the switch to change the profile")
            };
            assert_eq!(active.base(), NEXT);
            assert_eq!(played_base(&fixture), NEXT);
        },
    );
}

/// Two nightly builds the window's index offers (the registry offers only nightly, dev and
/// stable ids), installed and prepared beside the fixture's own: the newer first.
const OFFERED: [(&str, char); 2] = [
    ("nightly-2026-11-22-bbbbbbb", 'b'),
    ("nightly-2026-11-20-aaaaaaa", 'a'),
];

fn offered_build(tag: &str) {
    let base = backend::version_dir(tag);
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join(".installed"), []).unwrap();
    fs::write(base.join(backend::CLIENT), b"fixture offered client").unwrap();
    let resources = backend::resources(tag);
    fs::create_dir_all(&resources).unwrap();
    fs::write(resources.join("sunrise-resources.json"), b"{}").unwrap();
}

/// The catalogue the window is shown: only the offered builds, each mod's releases fitting the
/// builds `fits` names for it, marked as not fitting those `no` names, and neither for the rest.
fn window_index(
    fixture: &Fixture,
    fits: &[(&str, &[&str])],
    no: &[(&str, &[&str])],
) -> index_v2::Index {
    let mut index = fixture.catalogue.clone();
    index.builds = OFFERED
        .iter()
        .map(|(tag, commit)| index_v2::Build {
            id: (*tag).to_owned(),
            commit: commit.to_string().repeat(40),
            game: None,
        })
        .collect();
    let named = |list: &[(&str, &[&str])], id: &str| {
        list.iter()
            .find(|(mod_id, _)| *mod_id == id)
            .map(|(_, builds)| builds.iter().map(|b| (*b).to_owned()).collect())
            .unwrap_or_default()
    };
    // What the registry requires of a published entry (`Index::check`) that the in-memory
    // fixture leaves out: the window never downloads these, as the archives are installed.
    for project in &mut index.projects {
        project.description = format!("{} for the window's captures.", project.name);
        project.screenshots = vec![index_v2::Screenshot {
            path: format!("pages/{}/{}.png", project.id, "1".repeat(64)),
            caption: String::new(),
        }];
        for release in &mut project.releases {
            release.fits = named(fits, &project.mod_id);
            release.does_not_fit = named(no, &project.mod_id);
            release.sunrise = OFFERED[1].0.to_owned();
            release.published = "2026-11-20".into();
            release.file.url = format!(
                "https://fixture.invalid/{}-{}.smod",
                project.mod_id, release.version
            );
            release.file.attestation = format!("{}.sigstore.json", release.file.url);
        }
    }
    index.serial += 1;
    index.generated = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    index
}

/// Writes a played profile for the window's captures (`SUNRISE_CAPTURE_CASE`), with the index
/// the window is shown as `index.json` beside it: the capture job signs that with a disposable
/// key and builds the window with `capture-registry-key`. The profile plays the fixture's build
/// with Wayfinder, Lanterns and Minimap; two offered nightlies are installed beside it.
/// - `fresh`: nothing more.
/// - `needs` and `blocked`: then it switched to another build that has no release of Wayfinder,
///   which held it off (a finished switch, against `fresh`). In `needs` the Nov 20 nightly has
///   releases for all three, the Nov 22 one none of Wayfinder; in `blocked` Nov 22 has none of
///   Wayfinder and Nov 20 none of Lanterns, with Minimap not marked for it.
#[test]
#[ignore = "writes a window capture fixture; the capture job runs it"]
fn capture_fixture() {
    let Ok(case) = std::env::var("SUNRISE_CAPTURE_CASE") else {
        return;
    };
    Fixture::run(
        concat!(module_path!(), "::capture_fixture"),
        |mut fixture| {
            for (id, name) in [
                ("wayfinder", "Wayfinder"),
                ("lantern", "Lanterns"),
                ("minimap", "Minimap"),
            ] {
                fixture.project(id, name, V2Kind::Mod);
                fixture.release(id, "1.0.0", "", &[]);
            }
            fixture.install(&["wayfinder", "lantern", "minimap"]);
            for (tag, _) in OFFERED {
                offered_build(tag);
            }
            let [(n22, _), (n20, _)] = OFFERED;
            let all: &[&str] = &[n22, n20];
            let shown = match case.as_str() {
                "fresh" | "needs" => window_index(
                    &fixture,
                    &[
                        ("wayfinder", &[n20][..]),
                        ("lantern", all),
                        ("minimap", all),
                    ],
                    &[("wayfinder", &[n22][..])],
                ),
                "blocked" => window_index(
                    &fixture,
                    &[("lantern", &[n22][..]), ("minimap", &[n22][..])],
                    &[("wayfinder", all), ("lantern", &[n20][..])],
                ),
                other => panic!("unknown capture case {other}"),
            };
            if case != "fresh" {
                next_build();
                let mut held = (*fixture.index_for(NEXT)).clone();
                for project in held.projects.iter_mut().filter(|p| p.mod_id == "wayfinder") {
                    for release in &mut project.releases {
                        release.fits.retain(|b| b != NEXT);
                        release.does_not_fit.push(NEXT.to_owned());
                    }
                }
                let target = Target::of(&fixture.instance).unwrap();
                let switched = v2::switch_profile_build_v2_with(
                    &target,
                    target.identity(),
                    NEXT,
                    Some(BuildChoice::Keep),
                    v2::V2SwitchHooks {
                        switch: SwitchHooks {
                            cancellation: &native_mods::Cancellation::default(),
                            progress: &|_| {},
                            approve: &|_| Ok(SwitchDecision::TurnOff),
                            at_cutoff: &|| Ok(()),
                        },
                        confirm_publisher_change: None,
                        pin_dir: None,
                        recover_held: false,
                    },
                    || Ok(Arc::new(held.clone())),
                    &fetch_fixture,
                    &verify_fixture,
                )
                .unwrap();
                assert!(matches!(switched, Switched::Changed(_)));
            }
            shown.check().unwrap();
            fs::write(
                fixture.root.join("index.json"),
                serde_json::to_vec_pretty(&shown).unwrap(),
            )
            .unwrap();
        },
    );
}

/// The fixture's catalogue on both builds, with `id`'s releases marked as not fitting `not`.
fn index_without(fixture: &Fixture, id: &str, not: &[&str]) -> Arc<index_v2::Index> {
    let mut index = (*fixture.index_for(NEXT)).clone();
    for project in index.projects.iter_mut().filter(|p| p.mod_id == id) {
        for release in &mut project.releases {
            release.fits.retain(|build| !not.contains(&build.as_str()));
            release
                .does_not_fit
                .extend(not.iter().map(|build| build.to_string()));
        }
    }
    Arc::new(index)
}

/// The catalogue on both builds with each (mod, builds) marked as not fitting those builds.
fn index_marking(fixture: &Fixture, marks: &[(&str, &[&str])]) -> Arc<index_v2::Index> {
    let mut index = (*fixture.index_for(NEXT)).clone();
    for (id, not) in marks {
        for project in index.projects.iter_mut().filter(|p| p.mod_id == *id) {
            for release in &mut project.releases {
                release.fits.retain(|build| !not.contains(&build.as_str()));
                release
                    .does_not_fit
                    .extend(not.iter().map(|build| build.to_string()));
            }
        }
    }
    Arc::new(index)
}

/// A switch kept on `tag` under `policy`, exactly as the window runs it: held-off mods come
/// back as the policy says (`recover_held`), and the policy answers its question first. When it
/// leaves the question to the player, the player keeps the change with mods turned off.
fn switch_to(
    fixture: &Fixture,
    tag: &str,
    policy: SwitchPolicy,
    index: Arc<index_v2::Index>,
) -> Result<Switched, String> {
    switch_choosing(fixture, tag, Some(BuildChoice::Keep), policy, index)
}

/// [`switch_to`] saving `choice` about following.
fn switch_choosing(
    fixture: &Fixture,
    tag: &str,
    choice: Option<BuildChoice>,
    policy: SwitchPolicy,
    index: Arc<index_v2::Index>,
) -> Result<Switched, String> {
    let target = Target::of(&fixture.instance).unwrap();
    v2::switch_profile_build_v2_with(
        &target,
        target.identity(),
        tag,
        choice,
        v2::V2SwitchHooks {
            switch: SwitchHooks {
                cancellation: &native_mods::Cancellation::default(),
                progress: &|_| {},
                approve: &|question| Ok(policy.answer(question).unwrap_or(SwitchDecision::TurnOff)),
                at_cutoff: &|| Ok(()),
            },
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: policy.recover_held(),
        },
        || Ok(index),
        &fetch_fixture,
        &verify_fixture,
    )
}

#[test]
fn homes_switch_brings_back_a_held_mod_and_leaves_one_the_player_turned_off() {
    Fixture::run(
        concat!(
            module_path!(),
            "::homes_switch_brings_back_a_held_mod_and_leaves_one_the_player_turned_off"
        ),
        |mut fixture| {
            fixture.project("wayfinder", "Wayfinder", V2Kind::Mod);
            fixture.release("wayfinder", "1.0.0", "", &[]);
            fixture.project("lantern", "Lanterns", V2Kind::Mod);
            fixture.release("lantern", "1.0.0", "", &[(AMBER, EARLIER_BLOCK)]);
            fixture.install(&["wayfinder", "lantern"]);
            // The player turns Lanterns off themselves.
            mod_list::set_enabled(fixture.home(), "lantern", false).unwrap();
            next_build();
            // Wayfinder has no release for the next build: the switch holds it off.
            let index = index_without(&fixture, "wayfinder", &[NEXT]);
            let Switched::Changed(active) =
                switch_to(&fixture, NEXT, SwitchPolicy::Ask, index.clone()).unwrap()
            else {
                panic!("expected the switch to the next build")
            };
            let held: Vec<_> = active.holds().map(|hold| hold.id().to_owned()).collect();
            assert_eq!(held, ["wayfinder"]);
            assert!(!mod_list::is_enabled(fixture.home(), "wayfinder"));

            // Home's question counts the held mod as wanted, not the one turned off.
            let fit =
                mods_fit_by_build_v2(&index, fixture.home(), &[NEXT.to_owned(), BUILD.to_owned()])
                    .unwrap();
            assert_eq!(
                fit[0].1,
                [Blocker {
                    name: "Wayfinder".into(),
                    issue: FitIssue::NoRelease
                }]
            );
            assert!(fit[1].1.is_empty(), "{fit:?}");

            // The verdict changes before Home's switch publishes: it stops, nothing changes.
            let changed = index_without(&fixture, "wayfinder", &[NEXT, BUILD]);
            let before = fixture.snapshot(&[]);
            let outcome = switch_to(&fixture, BUILD, SwitchPolicy::KeepEveryMod, changed);
            assert!(
                matches!(outcome, Ok(Switched::Stayed)) || outcome.is_err(),
                "{:?}",
                outcome.map(|_| ())
            );
            assert_eq!(fixture.snapshot(&[]), before, "no change was published");
            assert!(!mod_list::is_enabled(fixture.home(), "wayfinder"));

            // With the verdict as Home saw it, the switch brings Wayfinder back on, keeps
            // Lanterns off, and keeps the build.
            let Switched::Changed(active) =
                // Lanterns, turned off by the player, has no release for the fixture's build: it is
                // held again, which is no omission of a wanted mod (review of #616).
                switch_to(
                    &fixture,
                    BUILD,
                    SwitchPolicy::KeepEveryMod,
                    index_marking(&fixture, &[("wayfinder", &[NEXT][..]), ("lantern", &[BUILD][..])]),
                )
                .unwrap()
            else {
                panic!("expected Home's switch to the build the mods have releases for")
            };
            assert_eq!(active.base(), BUILD);
            let held: Vec<_> = active.holds().map(|hold| hold.id().to_owned()).collect();
            assert_eq!(
                held,
                ["lantern"],
                "only the mod the player turned off is held"
            );
            assert!(mod_list::is_enabled(fixture.home(), "wayfinder"));
            assert!(
                !mod_list::is_enabled(fixture.home(), "lantern"),
                "a mod the player turned off stays off"
            );
            assert_eq!(saved_pin(&fixture).as_deref(), Some(BUILD));
        },
    );
}

/// The fixture's profile on the next build with Wayfinder held off, as an ordinary switch
/// leaves it when Wayfinder has no release there. The profile goes on following its channel.
fn on_next_with_wayfinder_held(fixture: &mut Fixture) -> Arc<index_v2::Index> {
    fixture.project("wayfinder", "Wayfinder", V2Kind::Mod);
    fixture.release("wayfinder", "1.0.0", "", &[]);
    fixture.install(&["wayfinder"]);
    next_build();
    let index = index_without(fixture, "wayfinder", &[NEXT]);
    let Switched::Changed(active) =
        switch_choosing(fixture, NEXT, None, SwitchPolicy::Ask, index.clone()).unwrap()
    else {
        panic!("expected the ordinary switch to the next build")
    };
    let held: Vec<_> = active.holds().map(|hold| hold.id().to_owned()).collect();
    assert_eq!(held, ["wayfinder"]);
    index
}

/// Home worked out its switch for a profile on another build; an ordinary switch then moved
/// the profile to that same build with Wayfinder held off. Home's switch there saves nothing,
/// so the profile isn't pinned to a build without a mod it wants (review of #616).
#[test]
fn homes_switch_to_the_build_the_profile_is_already_on_saves_nothing() {
    Fixture::run(
        concat!(
            module_path!(),
            "::homes_switch_to_the_build_the_profile_is_already_on_saves_nothing"
        ),
        |mut fixture| {
            let index = on_next_with_wayfinder_held(&mut fixture);
            let pin = saved_pin(&fixture);
            assert_ne!(
                pin.as_deref(),
                Some(NEXT),
                "the ordinary switch kept no pin"
            );
            let before = fixture.snapshot(&[]);
            let outcome = switch_to(&fixture, NEXT, SwitchPolicy::KeepEveryMod, index);
            assert!(
                outcome.is_err(),
                "Home's switch refuses a build the profile is already on"
            );
            assert_eq!(saved_pin(&fixture), pin, "no pin was saved");
            assert_eq!(fixture.snapshot(&[]), before, "nothing changed");
            assert!(!mod_list::is_enabled(fixture.home(), "wayfinder"));
        },
    );
}

/// Wayfinder, held off and still wanted, is withdrawn from the registry between Home's check
/// and its switch. The switch would remove it: Home's switch counts it as a wanted mod left
/// out and stops before any change (review of #616).
#[test]
fn homes_switch_stops_when_a_held_off_wanted_mod_would_be_removed() {
    Fixture::run(
        concat!(
            module_path!(),
            "::homes_switch_stops_when_a_held_off_wanted_mod_would_be_removed"
        ),
        |mut fixture| {
            on_next_with_wayfinder_held(&mut fixture);
            let mut withdrawn = (*index_without(&fixture, "wayfinder", &[NEXT])).clone();
            let project = withdrawn
                .projects
                .iter()
                .find(|project| project.mod_id == "wayfinder")
                .unwrap()
                .id
                .clone();
            withdrawn.revoked.push(index_v2::Revoked {
                project,
                sha256: None,
                reason: "Withdrawn by its publisher".into(),
                date: "2026-11-27".into(),
            });
            let before = fixture.snapshot(&[]);
            let outcome = switch_to(
                &fixture,
                BUILD,
                SwitchPolicy::KeepEveryMod,
                Arc::new(withdrawn),
            );
            assert!(
                matches!(outcome, Ok(Switched::Stayed)),
                "{:?}",
                outcome.map(|_| ())
            );
            assert_eq!(fixture.snapshot(&[]), before, "Wayfinder was not removed");
            assert_eq!(played_base(&fixture), NEXT);
        },
    );
}

fn installed_version(tag: &str, data_version: i32) {
    let base = backend::version_dir(tag);
    fs::create_dir_all(&base).unwrap();
    let mc = sunrise_launcher_domain::GameLine::of_tag(tag)
        .map(|line| line.as_str().to_owned())
        .unwrap_or_else(|| backend::PINNED_GAME.to_owned());
    fs::write(
        base.join("research-lock.json"),
        json!({"minecraft": {"version": mc, "client_sha1": "c", "server_sha1": "s"}}).to_string(),
    )
    .unwrap();
    fs::write(base.join(".installed"), []).unwrap();
    fs::write(base.join(backend::CLIENT), format!("fixture client {tag}")).unwrap();
    let resources = backend::resources(tag);
    assert!(resources.ends_with(&mc), "{resources:?} for {mc}");
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        resources.join("sunrise-resources.json"),
        json!({"data_version": data_version}).to_string(),
    )
    .unwrap();
}

fn world_with_version(home: &Path, folder: &str, data_version: i32) -> PathBuf {
    use std::io::Write as _;
    let save = home.join("saves").join(folder);
    fs::create_dir_all(&save).unwrap();
    let root = Tag::compound([(
        "Data",
        Tag::compound([
            ("LevelName", Tag::String(folder.into())),
            ("DataVersion", Tag::Int(data_version)),
        ]),
    )]);
    let raw = nbt::write_named(
        &NamedTag {
            name: "".into(),
            tag: root,
        },
        Limits::saved(),
    )
    .unwrap();
    let path = save.join("level.dat");
    let mut gz = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap();
    path
}

fn saved_game_line(fixture: &Fixture) -> Option<String> {
    let bytes = fs::read(backend::data_dir().join("instances.json")).ok()?;
    let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    doc.get("instances")?
        .get(&fixture.instance.id)?
        .get("game_line")?
        .as_str()
        .map(str::to_owned)
}

fn assert_active_pointer_has_no_game_line(fixture: &Fixture) {
    let raw = fs::read(fixture.home().join(crate::profile_txn::POINTER)).unwrap();
    Active::parse(&raw).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert!(value.get("game_line").is_none(), "{value}");
    if let Some(choice) = value.get("build_choice") {
        assert!(choice.get("game_line").is_none(), "{value}");
    }
}

fn switch_with_approve(
    fixture: &Fixture,
    tag: &str,
    choice: Option<BuildChoice>,
    approve: &dyn Fn(&SwitchQuestion) -> Result<SwitchDecision, String>,
) -> Result<Switched, String> {
    let target = Target::of(&fixture.instance).unwrap();
    let index = fixture.index_for(tag);
    v2::switch_profile_build_v2_with(
        &target,
        target.identity(),
        tag,
        choice,
        v2::V2SwitchHooks {
            switch: SwitchHooks {
                cancellation: &native_mods::Cancellation::default(),
                progress: &|_| {},
                approve,
                at_cutoff: &|| Ok(()),
            },
            confirm_publisher_change: None,
            pin_dir: None,
            recover_held: false,
        },
        || Ok(index),
        &fetch_fixture,
        &verify_fixture,
    )
}

#[test]
fn cross_mc_upgrade_26_3_to_26_4_cancels_atomically_and_confirms_game_line() {
    Fixture::run(
        concat!(
            module_path!(),
            "::cross_mc_upgrade_26_3_to_26_4_cancels_atomically_and_confirms_game_line"
        ),
        |fixture| {
            installed_version("26.3-0.1.0", 4700);
            installed_version("26.4-0.1.0", 4800);
            fs::create_dir_all(fixture.home()).unwrap();
            fixture.play_on("26.3-0.1.0");
            let level = world_with_version(fixture.home(), "Main World", 4700);
            let level_before = fs::read(&level).unwrap();
            assert_eq!(played_base(&fixture), "26.3-0.1.0");
            assert_eq!(saved_game_line(&fixture), None);

            let prompted = std::cell::Cell::new(0);
            let choice = Some(BuildChoice::Follow(crate::instances::Channel::Stable));
            let cancelled = switch_with_approve(&fixture, "26.4-0.1.0", choice, &|question| {
                prompted.set(prompted.get() + 1);
                assert_eq!(question.worlds.upgrade, ["Main World"]);
                assert!(question
                    .world_lines()
                    .iter()
                    .any(|line| line.contains("irreversibly upgraded")));
                assert_eq!(SwitchPolicy::KeepEveryMod.answer(question), None);
                Ok(SwitchDecision::Cancel)
            })
            .unwrap();
            assert!(matches!(cancelled, Switched::Stayed));
            assert_eq!(prompted.get(), 1);
            assert_eq!(played_base(&fixture), "26.3-0.1.0");
            assert_eq!(saved_game_line(&fixture), None);
            assert_eq!(fs::read(&level).unwrap(), level_before);

            let confirmed = switch_with_approve(&fixture, "26.4-0.1.0", choice, &|question| {
                prompted.set(prompted.get() + 1);
                assert_eq!(question.worlds.upgrade, ["Main World"]);
                Ok(SwitchDecision::TurnOff)
            })
            .unwrap();
            let Switched::Changed(active) = confirmed else {
                panic!("expected confirmed switch to 26.4-0.1.0");
            };
            assert_eq!(prompted.get(), 2);
            assert_eq!(active.base(), "26.4-0.1.0");
            assert_eq!(played_base(&fixture), "26.4-0.1.0");
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4"));
            assert_active_pointer_has_no_game_line(&fixture);
            assert_eq!(fs::read(&level).unwrap(), level_before);
        },
    );
}

#[test]
fn cross_mc_patch_upgrade_26_4_to_26_4_1_cancels_atomically_and_confirms_game_line() {
    Fixture::run(
        concat!(
            module_path!(),
            "::cross_mc_patch_upgrade_26_4_to_26_4_1_cancels_atomically_and_confirms_game_line"
        ),
        |fixture| {
            installed_version("26.4-0.1.0", 4800);
            installed_version("26.4.1-0.1.0", 4800);
            fs::create_dir_all(fixture.home()).unwrap();
            fixture.play_on("26.4-0.1.0");
            crate::instances::edit(&fixture.instance.id, |meta| {
                meta.game_line = sunrise_launcher_domain::GameLine::parse("26.4");
            })
            .unwrap();
            let level = world_with_version(fixture.home(), "Patch World", 4800);
            let level_before = fs::read(&level).unwrap();
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4"));

            let prompted = std::cell::Cell::new(0);
            let cancelled = switch_with_approve(&fixture, "26.4.1-0.1.0", None, &|question| {
                prompted.set(prompted.get() + 1);
                assert_eq!(question.worlds.upgrade, ["Patch World"]);
                assert!(question
                    .world_lines()
                    .iter()
                    .any(|line| line.contains("irreversibly upgraded")));
                Ok(SwitchDecision::Cancel)
            })
            .unwrap();
            assert!(matches!(cancelled, Switched::Stayed));
            assert_eq!(prompted.get(), 1);
            assert_eq!(played_base(&fixture), "26.4-0.1.0");
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4"));
            assert_eq!(fs::read(&level).unwrap(), level_before);

            let confirmed = switch_with_approve(&fixture, "26.4.1-0.1.0", None, &|question| {
                prompted.set(prompted.get() + 1);
                assert_eq!(question.worlds.upgrade, ["Patch World"]);
                Ok(SwitchDecision::TurnOff)
            })
            .unwrap();
            let Switched::Changed(active) = confirmed else {
                panic!("expected confirmed switch to 26.4.1-0.1.0");
            };
            assert_eq!(prompted.get(), 2);
            assert_eq!(active.base(), "26.4.1-0.1.0");
            assert_eq!(played_base(&fixture), "26.4.1-0.1.0");
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4.1"));
            assert_active_pointer_has_no_game_line(&fixture);
            assert_eq!(fs::read(&level).unwrap(), level_before);
        },
    );
}

#[test]
fn same_line_26_3_update_does_not_prompt_cross_version_world_upgrade() {
    Fixture::run(
        concat!(
            module_path!(),
            "::same_line_26_3_update_does_not_prompt_cross_version_world_upgrade"
        ),
        |fixture| {
            installed_version("26.3-0.1.0", 4700);
            installed_version("26.3-0.2.0", 4700);
            fs::create_dir_all(fixture.home()).unwrap();
            fixture.play_on("26.3-0.1.0");
            world_with_version(fixture.home(), "Same Line World", 4700);

            let outcome = switch_with_approve(&fixture, "26.3-0.2.0", None, &|question| {
                assert!(question.worlds.upgrade.is_empty(), "{question:?}");
                assert!(question.worlds.newer.is_empty(), "{question:?}");
                assert!(question
                    .world_lines()
                    .iter()
                    .all(|line| !line.contains("irreversibly upgraded")));
                Ok(SwitchDecision::TurnOff)
            })
            .unwrap();
            let Switched::Changed(active) = outcome else {
                panic!("expected switch to 26.3-0.2.0");
            };
            assert_eq!(active.base(), "26.3-0.2.0");
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.3"));
        },
    );
}

#[test]
fn cross_mc_patch_upgrade_recovers_game_line_after_interruption_without_choice() {
    Fixture::run(
        concat!(
            module_path!(),
            "::cross_mc_patch_upgrade_recovers_game_line_after_interruption_without_choice"
        ),
        |mut fixture| {
            installed_version("26.4-0.1.0", 4800);
            installed_version("26.4.1-0.1.0", 4800);
            fs::create_dir_all(fixture.home()).unwrap();
            fixture.play_on("26.4-0.1.0");
            crate::instances::edit(&fixture.instance.id, |meta| {
                meta.channel = Some(crate::instances::Channel::Stable);
                meta.version = None;
                meta.game_line = sunrise_launcher_domain::GameLine::parse("26.4");
            })
            .unwrap();
            let meta_path = backend::data_dir().join("instances.json");
            let pre_switch_meta = fs::read(&meta_path).unwrap();
            fixture.instance = crate::instances::selection().unwrap();

            let outcome = switch_with_approve(&fixture, "26.4.1-0.1.0", None, &|_| {
                Ok(SwitchDecision::TurnOff)
            })
            .unwrap();
            let Switched::Changed(active) = outcome else {
                panic!("expected switch to 26.4.1-0.1.0");
            };
            assert_eq!(active.base(), "26.4.1-0.1.0");
            let committed = active
                .build_choice()
                .expect("cross-line switch must commit a recoverable build_choice");
            assert_ne!(committed.id, [0; 16]);
            assert_active_pointer_has_no_game_line(&fixture);

            // Simulate exit/crash right after active-build.json commit before instances.json saves.
            fs::write(&meta_path, &pre_switch_meta).unwrap();
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4"));

            let recovered = crate::instances::list()
                .into_iter()
                .find(|inst| inst.id == fixture.instance.id)
                .unwrap();
            assert_eq!(recovered.game_line.as_str(), "26.4.1");
            assert_eq!(recovered.channel, crate::instances::Channel::Stable);
            assert_eq!(recovered.version, None);
            assert_eq!(saved_game_line(&fixture).as_deref(), Some("26.4.1"));
        },
    );
}
