use super::*;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use sunrise_launcher_domain::{IndexedBuild, IndexedSdk};
use sunrise_launcher_release_verify::SigningKey;

const SAMPLE: &str =
    include_str!("../../../crates/release-verify/tests/release-index/release-index.json");
const NOW: u64 = 1_800_000_000;
const PREFER: CachePolicy = CachePolicy::PreferCache;
const REVALIDATE: CachePolicy = CachePolicy::Revalidate;

/// Where a loaded index came from, as the log tells it.
#[derive(Debug, PartialEq, Eq)]
enum Origin {
    Fresh,
    Saved,
}

/// What the server holds during one attempt.
enum Served {
    Files(Vec<u8>, Vec<u8>),
    NoIndex,
    NoSignature(Vec<u8>),
    Offline,
}

/// A scripted server and a scratch store; any request past the script fails the test.
struct World {
    key: SigningKey,
    dir: tempfile::TempDir,
    script: RefCell<VecDeque<Served>>,
    serving: RefCell<Option<Served>>,
    slept: RefCell<Vec<Duration>>,
    lines: RefCell<Vec<String>>,
    now: Cell<u64>,
}

impl World {
    fn new() -> Self {
        Self {
            key: SigningKey::generate().unwrap().0,
            dir: tempfile::tempdir().unwrap(),
            script: RefCell::default(),
            serving: RefCell::default(),
            slept: RefCell::default(),
            lines: RefCell::default(),
            now: Cell::new(NOW),
        }
    }

    fn signed(&self, json: &str) -> Served {
        let signature = self.key.sign_index(json.as_bytes());
        Served::Files(json.into(), signature.into())
    }

    fn index(&self, serial: u64) -> Served {
        self.signed(&with(|index| index["serial"] = serial.into()))
    }

    fn badly_signed(&self, serial: u64) -> Served {
        match (self.index(serial), self.index(serial + 1)) {
            (Served::Files(json, _), Served::Files(_, signature)) => Served::Files(json, signature),
            _ => unreachable!(),
        }
    }

    fn serve(&self, script: impl IntoIterator<Item = Served>) -> &Self {
        self.script.borrow_mut().extend(script);
        self
    }

    fn run<T>(&self, keys: &[PublicKey], run: impl FnOnce(&Client<'_>) -> T) -> T {
        let fetch = |file: &'static str, limit: usize| {
            if file == index::FILE {
                let next = self.script.borrow_mut().pop_front();
                self.serving
                    .replace(Some(next.expect("an unexpected request")));
            }
            let mut body = match self.serving.borrow().as_ref().unwrap() {
                Served::Files(json, _) | Served::NoSignature(json) if file == index::FILE => {
                    json.clone()
                }
                Served::Files(_, signature) => signature.clone(),
                Served::NoIndex | Served::NoSignature(_) => return Err(Failure::NotFound(file)),
                Served::Offline => return Err(Failure::Network("answered 502".into())),
            };
            body.truncate(limit + 1);
            Ok(body)
        };
        run(&Client {
            store: self.store(),
            keys,
            now: self.now.get(),
            fetch: &fetch,
            sleep: &|wait| self.slept.borrow_mut().push(wait),
            log: &|line| self.lines.borrow_mut().push(line.to_owned()),
        })
    }

    fn load(&self, policy: CachePolicy) -> Result<ReleaseIndex, LoadError> {
        let answer = self.run(&[self.key.public()], |client| client.load(policy));
        assert!(self.script.borrow().is_empty(), "a request was not made");
        answer
    }

    /// The serial loaded and where it came from.
    fn loaded(&self, policy: CachePolicy) -> (u64, Origin) {
        let before = self.lines.borrow().len();
        let index = self.load(policy).unwrap();
        let lines = self.lines.borrow();
        let mut lines = lines[before..].iter();
        let origin = if lines.any(|line| line.contains("fallback=last-good")) {
            Origin::Saved
        } else {
            Origin::Fresh
        };
        (index.serial, origin)
    }

    fn store(&self) -> Store {
        Store::new(self.dir.path().join(FOLDER))
    }

    fn file(&self) -> std::path::PathBuf {
        self.dir.path().join(FOLDER).join("last-good.json")
    }

    fn kept(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.file()).unwrap()).unwrap()
    }

    fn tamper(&self, change: impl FnOnce(&mut Value)) {
        let mut kept = self.kept();
        change(&mut kept);
        std::fs::write(self.file(), kept.to_string()).unwrap();
    }

    fn lines(&self) -> Vec<String> {
        self.lines.take()
    }

    fn later(&self, seconds: u64) {
        self.now.set(self.now.get() + seconds);
    }
}

/// The sample index, changed.
fn with(change: impl FnOnce(&mut Value)) -> String {
    let mut index: Value = serde_json::from_str(SAMPLE).unwrap();
    change(&mut index);
    index.to_string()
}

fn parsed(json: &str) -> ReleaseIndex {
    let key = SigningKey::generate().unwrap().0;
    let signature = key.sign_index(json.as_bytes());
    index::verify(json.as_bytes(), signature.as_bytes(), &[key.public()], None).unwrap()
}

#[test]
fn a_verified_index_is_used_and_kept_exactly_as_signed() {
    let world = World::new();
    world.serve([world.index(7)]);
    assert_eq!(world.loaded(PREFER), (7, Origin::Fresh));
    let kept = world.kept();
    assert_eq!(kept["serial"], 7);
    assert_eq!(kept["checked"], NOW);
    assert_eq!(kept["json"], with(|index| index["serial"] = 7.into()));
    assert!(world.slept.borrow().is_empty());
    assert!(world.lines().is_empty());
}

#[test]
fn a_fresh_copy_spends_no_request_and_revalidate_always_asks() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    world.later(FRESH_SECS - 1);
    assert_eq!(world.loaded(PREFER), (7, Origin::Fresh));
    world.serve([world.index(8)]);
    assert_eq!(world.loaded(REVALIDATE), (8, Origin::Fresh));
    world.later(FRESH_SECS);
    world.serve([world.index(9)]);
    assert_eq!(world.loaded(PREFER), (9, Origin::Fresh));
    // The clock was set back: the copy is from the future, so it isn't fresh.
    world.now.set(NOW - 10);
    world.serve([world.index(9)]);
    assert_eq!(world.loaded(PREFER), (9, Origin::Fresh));
    assert!(world.lines().is_empty());
}

#[test]
fn a_missing_file_or_bad_signature_is_asked_for_once_more_after_two_seconds() {
    type First = fn(&World) -> Served;
    let firsts: [First; 3] = [
        |_| Served::NoIndex,
        |_| Served::NoSignature(SAMPLE.into()),
        |world| world.badly_signed(7),
    ];
    for first in firsts {
        let world = World::new();
        world.serve([first(&world), world.index(7)]);
        assert_eq!(world.loaded(PREFER), (7, Origin::Fresh));
        assert_eq!(*world.slept.borrow(), [Duration::from_secs(2)]);
        assert!(world.lines().is_empty());

        // `serve` holds exactly two attempts, so a third would panic.
        let world = World::new();
        world.serve([first(&world), first(&world)]);
        assert!(world.load(PREFER).is_err());
        assert_eq!(world.slept.borrow().len(), 1);
    }
}

#[test]
fn every_failure_uses_the_last_good_copy_and_says_why() {
    type Bad = fn(&World) -> Vec<Served>;
    let cases: [(&str, &str, Bad); 9] = [
        ("not-found", "release-index.json.sig answered 404", |_| {
            vec![
                Served::NoSignature(SAMPLE.into()),
                Served::NoSignature(SAMPLE.into()),
            ]
        }),
        ("network", "HTTP 502", |_| vec![Served::Offline]),
        ("bad-signature", "not signed", |world| {
            vec![world.badly_signed(9), world.badly_signed(9)]
        }),
        ("too-large", "262144", |world| {
            vec![world.signed(&" ".repeat(index::MAX_INDEX_BYTES + 1))]
        }),
        ("malformed", "malformed", |world| vec![world.signed("{}")]),
        ("wrong-kind", "other", |world| {
            vec![world.signed(&with(|index| index["kind"] = "other".into()))]
        }),
        ("wrong-repository", "a/b", |world| {
            vec![world.signed(&with(|index| index["repository"] = "a/b".into()))]
        }),
        ("unsupported-schema", "update the launcher", |world| {
            vec![world.signed(&with(|index| index["schema"] = 2.into()))]
        }),
        ("rollback", "serial 6", |world| vec![world.index(6)]),
    ];
    for (reason, detail, bad) in cases {
        let world = World::new();
        world.serve([world.index(7)]);
        world.loaded(PREFER);
        world.later(FRESH_SECS);
        world.serve(bad(&world));
        assert_eq!(world.loaded(PREFER), (7, Origin::Saved), "{reason}");
        let lines = world.lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        let start = format!("release-index: fallback=last-good reason={reason} serial=7 detail=\"");
        assert!(lines[0].starts_with(&start), "{lines:?}");
        assert!(lines[0].contains(detail), "{lines:?}");
        let kept = world.kept();
        assert_eq!(kept["serial"], 7, "{reason}");
        assert_eq!(kept["failure"], reason);

        // Nothing saved: GitHub's API. A lower serial is no failure without a floor.
        if reason != "rollback" {
            let world = World::new();
            world.serve(bad(&world));
            let error = world.load(PREFER).unwrap_err();
            assert_eq!(error.0.as_str(), reason);
            let lines = world.lines();
            assert_eq!(lines.len(), 1, "{lines:?}");
            let start =
                format!("release-index: fallback=github-api reason={reason} serial=- detail=\"");
            assert!(lines[0].starts_with(&start), "{lines:?}");
        }
    }
}

#[test]
fn a_diagnostic_stays_on_one_line() {
    assert_eq!(
        diagnostic(Fallback::Nothing, Reason::Store, None, "a \"b\"\nc"),
        r#"release-index: fallback=none reason=store serial=- detail="a \"b\"\nc""#
    );
}

#[test]
fn network_and_disk_errors_keep_addresses_and_paths_out_of_the_log() {
    let network = Failure::Network("No connection: https://user.example/secret".into());
    let disk = std::io::Error::other("/home/ada/Private: denied");
    for failure in [network, Failure::Store(disk.into())] {
        let detail = failure.detail();
        assert!(
            !detail.contains("example") && !detail.contains("ada"),
            "{detail}"
        );
    }
}

#[test]
fn the_highest_serial_outlives_the_copy_and_never_goes_down() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(REVALIDATE);
    world.serve([world.index(7)]);
    assert_eq!(world.loaded(REVALIDATE), (7, Origin::Fresh));
    world.serve([world.index(9)]);
    assert_eq!(world.loaded(REVALIDATE), (9, Origin::Fresh));
    world.tamper(|kept| kept["json"] = "".into());
    world.serve([world.index(8)]);
    assert_eq!(world.load(REVALIDATE).unwrap_err().0, Reason::Rollback);
    assert_eq!(world.kept()["serial"], 9);
}

#[test]
fn a_changed_copy_is_dropped_but_its_serial_is_kept() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    world.tamper(|kept| {
        let json = kept["json"].as_str().unwrap().replace("26.3", "26.9");
        kept["json"] = json.into();
    });
    world.serve([Served::Offline]);
    assert_eq!(world.load(PREFER).unwrap_err().0, Reason::Network);
    let lines = world.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("release-index: fallback=none reason=bad-signature serial=7"),
        "{lines:?}"
    );
    assert!(lines[0].contains("dropped the saved copy"), "{lines:?}");
    assert!(
        lines[1].starts_with("release-index: fallback=github-api reason=network serial=7"),
        "{lines:?}"
    );
    let kept = world.kept();
    assert_eq!((&kept["json"], &kept["serial"]), (&json!(""), &json!(7)));
    world.serve([world.index(6)]);
    assert_eq!(world.load(REVALIDATE).unwrap_err().0, Reason::Rollback);
}

#[test]
fn the_saved_copy_is_checked_with_the_current_keys() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    let other = SigningKey::generate().unwrap().0;
    world.serve([Served::Offline]);
    let answer = world.run(&[other.public()], |client| client.load(PREFER));
    assert_eq!(answer.unwrap_err().0, Reason::Network);
}

#[test]
fn a_lowered_serial_on_disk_does_not_lower_the_floor_below_the_copy() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    world.tamper(|kept| kept["serial"] = 1.into());
    world.serve([world.index(6)]);
    assert_eq!(world.loaded(REVALIDATE), (7, Origin::Saved));
}

#[test]
fn a_damaged_store_is_said_and_replaced() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    world.tamper(|kept| kept["checked"] = "soon".into());
    world.serve([world.index(6)]);
    assert_eq!(world.load(PREFER).unwrap_err().0, Reason::Rollback);
    let lines = world.lines();
    assert!(
        lines[0].starts_with("release-index: fallback=none reason=store serial=7"),
        "{lines:?}"
    );

    std::fs::write(world.file(), "{").unwrap();
    world.serve([world.index(8)]);
    assert_eq!(world.loaded(PREFER), (8, Origin::Fresh));
    assert!(world.lines()[0].contains("reason=store serial=-"));
    assert_eq!(world.kept()["serial"], 8);
}

#[test]
fn an_unreadable_store_accepts_no_index() {
    let world = World::new();
    std::fs::create_dir_all(world.file()).unwrap();
    // No request is scripted: without the floor, no answer could be accepted.
    assert_eq!(world.load(PREFER).unwrap_err().0, Reason::Store);
    let lines = world.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("release-index: fallback=github-api reason=store serial=-"),
        "{lines:?}"
    );
}

#[test]
fn an_index_that_cannot_be_saved_is_used_and_said() {
    let world = World::new();
    let lock = world.dir.path().join(FOLDER).join(".last-good.lock");
    std::fs::create_dir_all(lock).unwrap();
    world.serve([world.index(7)]);
    assert_eq!(world.loaded(PREFER), (7, Origin::Fresh));
    let lines = world.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("release-index: fallback=none reason=store serial=-"),
        "{lines:?}"
    );
}

#[test]
fn a_failed_attempt_is_not_repeated_until_it_is_old() {
    let world = World::new();
    world.serve([Served::Offline]);
    assert!(world.load(PREFER).is_err());
    world.lines();
    world.later(FRESH_SECS - 1);
    assert_eq!(world.load(PREFER).unwrap_err().0, Reason::Network);
    let lines = world.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("release-index: fallback=github-api reason=network"),
        "{lines:?}"
    );
    assert!(
        lines[0].contains("the last attempt failed 299 s ago"),
        "{lines:?}"
    );
    // A manual check asks anyway, and its success ends the wait.
    world.serve([world.index(7)]);
    assert_eq!(world.loaded(REVALIDATE), (7, Origin::Fresh));
    assert_eq!(world.kept()["failure"], Value::Null);
    world.later(FRESH_SECS);
    world.serve([Served::Offline]);
    assert_eq!(world.loaded(PREFER), (7, Origin::Saved));
    assert_eq!(world.loaded(PREFER), (7, Origin::Saved));
    world.later(FRESH_SECS);
    world.serve([world.index(8)]);
    assert_eq!(world.loaded(PREFER), (8, Origin::Fresh));
}

#[test]
fn a_newer_index_accepted_meanwhile_is_not_replaced() {
    let world = World::new();
    world.serve([world.index(5)]);
    world.loaded(PREFER);
    let newer = with(|index| index["serial"] = 9.into());
    let signature = world.key.sign_index(newer.as_bytes());
    // The other launcher finishes while this one waits to ask again.
    let serve = RefCell::new(VecDeque::from([Served::NoIndex, world.index(7)]));
    let current = RefCell::new(None);
    let loaded = Client {
        store: world.store(),
        keys: &[world.key.public()],
        now: NOW,
        fetch: &|file, _| {
            if file == index::FILE {
                current.replace(serve.borrow_mut().pop_front());
            }
            match current.borrow().as_ref().unwrap() {
                Served::Files(json, _) if file == index::FILE => Ok(json.clone()),
                Served::Files(_, signature) => Ok(signature.clone()),
                _ => Err(Failure::NotFound(file)),
            }
        },
        sleep: &|_| {
            let accepted = world.store().accept(9, &newer, &signature, NOW).unwrap();
            assert_eq!(accepted, None);
        },
        log: &|line| world.lines.borrow_mut().push(line.to_owned()),
    }
    .load(REVALIDATE)
    .unwrap();
    assert_eq!(loaded.serial, 9);
    assert!(world.lines()[0].contains("fallback=last-good reason=rollback serial=9"));
    assert_eq!(world.kept()["serial"], 9);
}

#[test]
fn a_store_shared_by_many_threads_keeps_the_highest_serial() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for serial in 1..=24 {
            let store = Store::new(dir.path().to_owned());
            scope.spawn(move || store.accept(serial, &serial.to_string(), "", NOW).unwrap());
        }
    });
    let (kept, damaged) = Store::new(dir.path().to_owned()).read().unwrap();
    assert!(!damaged);
    assert_eq!((kept.serial, kept.json.as_str()), (Some(24), "24"));
}

#[test]
fn a_fresh_only_read_never_gives_the_saved_copy() {
    let world = World::new();
    world.serve([world.index(7)]);
    world.loaded(PREFER);
    let keys = [world.key.public()];
    world.serve([Served::Offline]);
    let answer = world.run(&keys, |client| client.load_fresh(Fallback::Nothing));
    assert_eq!(answer.unwrap_err().0, Reason::Network);
    let lines = world.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("release-index: fallback=none reason=network serial=7"),
        "{lines:?}"
    );
    world.serve([world.index(8)]);
    let answer = world.run(&keys, |client| client.load_fresh(Fallback::Nothing));
    assert_eq!(answer.unwrap().serial, 8);
}

#[test]
fn junk_in_the_signature_file_does_not_spoil_the_saved_copy() {
    let world = World::new();
    let json = with(|index| index["serial"] = 7.into());
    let mut signature = b"\xff\xfe junk\n".to_vec();
    signature.extend(world.key.sign_index(json.as_bytes()).bytes());
    world.serve([Served::Files(json.into(), signature)]);
    world.loaded(PREFER);
    assert_eq!(world.loaded(PREFER), (7, Origin::Fresh));
}

fn row<'a>(rows: &'a [Value], tag: &str) -> &'a Value {
    let found = rows.iter().find(|row| row["tag_name"] == tag);
    found.unwrap_or_else(|| panic!("no row {tag}"))
}

fn indexed(row: &Value) -> IndexedBuild {
    serde_json::from_value(row["indexed"].clone()).unwrap()
}

fn game_with(json: &str, launcher: &str) -> (Vec<Value>, Vec<String>) {
    let launcher = semver::Version::parse(launcher).unwrap();
    let index = parsed(json);
    let (rows, too_new) = rows::game(&index, Some(&launcher));
    (rows, too_new.into_iter().map(str::to_owned).collect())
}

#[test]
fn the_sample_gives_every_build_as_a_release_row() {
    let (rows, too_new) = game_with(SAMPLE, "1.5.0");
    assert_eq!(rows.len(), 6);
    assert!(too_new.is_empty());
    let nightly = row(&rows, "nightly");
    assert_eq!(nightly["name"], "Nightly 2026-11-20 · 9425651");
    assert_eq!(nightly["prerelease"], true);
    assert_eq!(nightly["draft"], false);
    assert_eq!(nightly["published_at"], "2026-11-20T02:35:28Z");
    let commit = nightly["target_commitish"].as_str().unwrap();
    assert!(commit.starts_with("9425651") && commit.len() == 40);
    let assets = nightly["assets"].as_array().unwrap();
    let archive = row_named(assets, "sunrise-linux-x86_64.tar.gz");
    assert!(archive["size"].as_u64().unwrap() > 0);
    assert_eq!(indexed(nightly).sums.len(), 64);
}

fn row_named<'a>(assets: &'a [Value], name: &str) -> &'a Value {
    assets.iter().find(|asset| asset["name"] == name).unwrap()
}

#[test]
fn a_stable_row_carries_the_full_commit() {
    let json = with(|index| {
        let mut build = index["lines"][0]["nightly"]["builds"][0].clone();
        build["tag"] = "26.4-0.1.0".into();
        build["build"] = "26.4-0.1.0".into();
        build["title"] = "Sunrise 26.4-0.1.0".into();
        index["lines"][0]["stable"]["builds"] = json!([build]);
    });
    let (rows, _) = game_with(&json, "1.5.0");
    let stable = row(&rows, "26.4-0.1.0");
    assert_eq!(stable["prerelease"], false);
    assert_eq!(stable["target_commitish"].as_str().unwrap().len(), 40);
}

#[test]
fn sdk_targets_need_the_runtime_and_the_programs_of_the_same_sdk() {
    const LINUX: &str = "x86_64-unknown-linux-gnu";
    let sdk = |change: fn(&mut Value, &mut Value)| {
        let json = with(|index| {
            let commit = index["lines"][0]["nightly"]["builds"][0]["commit"].clone();
            let sdks = index["sdks"].as_array_mut().unwrap();
            let at = sdks.iter().position(|sdk| sdk["commit"] == commit).unwrap();
            let mut sdk = sdks[at].take();
            for (_, kinds) in sdk["targets"].as_object_mut().unwrap() {
                kinds.as_array_mut().unwrap().push("programs".into());
            }
            change(&mut index["lines"][0]["nightly"]["builds"][0], &mut sdk);
            index["sdks"][at] = sdk;
        });
        let (rows, too_new) = game_with(&json, "1.5.0");
        (indexed(row(&rows, "nightly")).sdk, too_new)
    };
    let targets = |sdk: &IndexedSdk| match sdk {
        IndexedSdk::Targets(targets) => targets.clone(),
        other => panic!("{other:?}"),
    };
    let (all, _) = sdk(|_, _| {});
    let mac_and_windows = ["aarch64-apple-darwin", "x86_64-pc-windows-gnu"];
    assert_eq!(targets(&all), [&mac_and_windows[..], &[LINUX]].concat());
    let (no_programs, _) = sdk(|_, sdk| sdk["targets"][LINUX] = json!(["api", "runtime"]));
    assert_eq!(targets(&no_programs), mac_and_windows);
    let (no_runtime, _) = sdk(|_, sdk| sdk["targets"][LINUX] = json!(["programs"]));
    assert_eq!(targets(&no_runtime), mac_and_windows);
    let (absent, _) = sdk(|build, _| build["sdk"] = Value::Null);
    assert_eq!(absent, IndexedSdk::Absent);
    let (differs, _) = sdk(|build, _| build["sdk"] = "0".repeat(64).into());
    assert_eq!(differs, IndexedSdk::Unresolved);
    let (other_commit, _) = sdk(|_, sdk| sdk["commit"] = "0".repeat(40).into());
    assert_eq!(other_commit, IndexedSdk::Unresolved);

    let refused: [fn(&mut Value, &mut Value); 4] = [
        |build, _| build["release"]["contract"] = 2.into(),
        |build, _| build["release"]["launcher_min"] = "1.5.1".into(),
        |build, _| build["release"]["launcher_min"] = "soon".into(),
        |build, sdk| {
            build["release"]["contract"] = 2.into();
            sdk["index"] = "0".repeat(64).into();
        },
    ];
    for change in refused {
        let (offered, too_new) = sdk(change);
        assert_eq!(targets(&offered), [""; 0]);
        assert_eq!(too_new, ["nightly"]);
    }
    let (legacy, too_new) = sdk(|build, _| build["release"] = Value::Null);
    assert_eq!(targets(&legacy).len(), 3);
    assert!(too_new.is_empty());
}

#[test]
fn launcher_rows_are_the_mirrored_releases_under_their_own_tags() {
    let index = parsed(&with(|index| {
        index["launcher"]["releases"][1]["mirror"]["repository"] = "someone/else".into();
    }));
    let rows = launcher_rows(&index);
    let mirrored = index
        .launcher
        .releases
        .iter()
        .filter(|r| r.mirror.is_some());
    assert_eq!(rows.len(), mirrored.count() - 1);
    assert_eq!(rows[0]["tag_name"], "v1.5.0");
    assert_eq!(rows[0]["name"], "Sunrise Launcher 1.5.0");
    assert!(rows.iter().all(|row| row["tag_name"] != "v1.4.1"));
    let assets = rows[0]["assets"].as_array().unwrap();
    let setup = row_named(assets, "sunrise-launcher-setup.exe");
    assert_eq!(setup["size"], 73_383_424);
}

#[test]
fn sums_need_both_the_published_tag_and_the_build() {
    let index = parsed(SAMPLE);
    let build = &index.lines[0].nightly.builds[0];
    let sums = |source, tag| rows::sums(&index, source, tag);
    assert_eq!(sums("nightly", &build.build), Some(build.sums.clone()));
    assert_eq!(sums("nightly", "nightly-2026-11-19-520fc48"), None);
    assert_eq!(sums(&build.build, &build.build), None);
}

#[test]
fn a_download_stops_just_past_the_limit_and_tells_a_missing_file_apart() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let answers = [
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\n123456789",
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ];
        answers.map(|answer| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let read = stream.read(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            request.lines().next().unwrap().to_owned()
        })
    });
    crate::signed::TEST_GAME_ASSET_ORIGIN.set(Some(origin));
    let body = download(index::FILE, 4);
    let missing = download(index::SIGNATURE_FILE, 4);
    let refused = download(index::FILE, 4);
    crate::signed::TEST_GAME_ASSET_ORIGIN.set(None);
    assert_eq!(body.unwrap(), b"12345");
    assert_eq!(missing.unwrap_err().reason(), Reason::NotFound);
    let refused = refused.unwrap_err();
    assert_eq!(refused.reason(), Reason::Network);
    assert_eq!(refused.detail(), "HTTP 403");
    let requests = server.join().unwrap();
    assert_eq!(
        requests[0],
        "GET /release-index/release-index.json HTTP/1.1"
    );
    assert_eq!(
        requests[1],
        "GET /release-index/release-index.json.sig HTTP/1.1"
    );
}
