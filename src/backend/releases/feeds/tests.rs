use super::*;
use crate::backend::release_index::testing::{sample, with, Served, World, NOW, SAMPLE};
use crate::instances::Channel::{Nightly, Stable};
use serde_json::json;
use std::cell::RefCell;

const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
const STABLE: &str = "26.3-0.1.0";
const NIGHTLY: &str = "nightly-26.4-2026-12-20-1a2b3c4";
const DATED: &str = "nightly-26.4-2026-12-20";

fn row(tag: &str) -> Value {
    json!({"tag_name": tag, "assets": []})
}

fn dated_row() -> Value {
    json!({"tag_name": DATED, "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true,
        "target_commitish": COMMIT, "assets": []})
}

fn release(tag: &str, nightly: Option<&str>) -> Release {
    let list = [row(STABLE)];
    let mut release = find_build(&list, STABLE).unwrap();
    release.tag = tag.into();
    release.nightly = nightly.map(str::to_owned);
    release
}

fn no_request(tag: &str) -> Result<Option<Value>, FeedError> {
    panic!("asked for {tag}")
}

fn no_api(repo: &str, _: CachePolicy) -> Result<Vec<Value>, FeedError> {
    panic!("asked GitHub for {repo}'s releases")
}

fn api_down(_: &str, _: CachePolicy) -> Result<Vec<Value>, FeedError> {
    Err(FeedError("answered 503".into()))
}

/// The feeds over `world`'s index server and the API `list`.
fn feeds<T>(world: &World, list: &ReadList<'_>, run: impl FnOnce(&Feeds<'_>) -> T) -> T {
    let release = |repo: &str, tag: &str| {
        assert_eq!((repo, tag), (LAUNCHER_REPO, NEWER_LAUNCHER));
        Ok(Some(json!({"tag_name": tag, "body": "Notes"})))
    };
    world.online(|index| {
        run(&Feeds {
            index,
            list,
            release: &release,
        })
    })
}

const NEWER_LAUNCHER: &str = "v99.0.0";
const LAUNCHER_FILE: &str = "launcher-fixture.tar.gz";

fn sample_launcher(rows: &[Value]) -> bool {
    rows[0]["tag_name"] == "v1.5.0"
}

/// The two files that sign [`NEWER_LAUNCHER`], and the digest of the first.
fn signed_launcher(world: &World) -> (String, String, String) {
    use sunrise_launcher_release_verify::{launcher_message, sha256_hex, sums_file};
    let sums = sums_file(&[(LAUNCHER_FILE.into(), sha256_hex(b"launcher"))]);
    let message = launcher_message(NEWER_LAUNCHER, sums.as_bytes());
    let digest = sha256_hex(sums.as_bytes());
    (sums, world.key.sign_bytes(&message), digest)
}

fn offered_launcher(
    world: &World,
    policy: CachePolicy,
    list: &ReadList<'_>,
) -> Result<Option<Release>, LauncherCheckError> {
    let (sums, signature, _) = signed_launcher(world);
    let keys = [world.key.public()];
    feeds(world, list, |feeds| {
        feeds.launcher_offer(policy, Some(LAUNCHER_FILE), &keys, |url| {
            let file = if url.ends_with(".sig") {
                &signature
            } else {
                &sums
            };
            Ok(Some(file.clone().into_bytes()))
        })
    })
}

/// A world whose index was read once, `ago` seconds before now.
fn read_before(ago: u64) -> World {
    let world = World::new();
    world.serve([world.signed(&sample())]);
    feeds(&world, &no_api, |feeds| feeds.game()).unwrap();
    world.later(ago);
    world
}

fn assert_said(world: &World, start: &str) {
    let lines = world.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let start = format!("release-index: {start}");
    assert!(lines[0].starts_with(&start), "{lines:?}");
}

/// What GitHub lists after the sample was saved.
fn newer(repo: &str, policy: CachePolicy) -> Result<Vec<Value>, FeedError> {
    // Its own saved list may be used only if it is no older than the index's copy.
    assert!(policy == CachePolicy::NotOlderThan(NOW));
    Ok(match repo {
        LAUNCHER_REPO => vec![json!({"tag_name": NEWER_LAUNCHER,
            "assets": [{"name": LAUNCHER_FILE, "size": 1}]})],
        GAME_REPO => vec![json!({"tag_name": "nightly", "prerelease": true,
            "name": "Nightly 2026-12-22 · 1a2b3c4", "target_commitish": COMMIT, "assets": []})],
        other => panic!("{other}"),
    })
}

const DAY: u64 = 24 * 60 * 60;

/// The ways an index stops being usable for good, each after a copy was saved.
fn lost_for_good() -> [(&'static str, World); 3] {
    let schema = read_before(DAY / 2);
    schema.serve([schema.signed(&with(|index| index["schema"] = 2.into()))]);
    let signature = read_before(DAY / 2);
    signature.serve([signature.badly_signed(1), signature.badly_signed(1)]);
    let withdrawn = read_before(DAY + 1);
    withdrawn.serve([Served::NoIndex, Served::NoIndex]);
    [
        ("unsupported-schema", schema),
        ("bad-signature", signature),
        ("not-found", withdrawn),
    ]
}

#[test]
fn an_index_lost_for_good_hides_no_newer_launcher_and_no_newer_build() {
    for (reason, world) in lost_for_good() {
        let offer = offered_launcher(&world, CachePolicy::PreferCache, &newer);
        assert_eq!(offer.unwrap().unwrap().tag, NEWER_LAUNCHER, "{reason}");
        assert_said(&world, &format!("fallback=github-api reason={reason}"));
        let list = feeds(&world, &newer, |feeds| feeds.game()).unwrap();
        assert!(find_build(&list, "nightly-2026-12-22-1a2b3c4").is_some());
        assert_said(&world, &format!("fallback=github-api reason={reason}"));
    }
}

#[test]
fn with_the_api_down_too_the_saved_copy_is_used_and_said() {
    for (reason, world) in lost_for_good() {
        let launcher = |feeds: &Feeds<'_>| feeds.launcher(CachePolicy::PreferCache);
        let rows = feeds(&world, &api_down, launcher).unwrap();
        assert!(sample_launcher(&rows));
        let lines = world.lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        let start = format!("release-index: fallback=last-good reason={reason}");
        assert!(lines[0].starts_with(&start), "{lines:?}");
        assert!(lines[0].contains("GitHub's API: HTTP 503"), "{lines:?}");
        let list = feeds(&world, &api_down, |feeds| feeds.game()).unwrap();
        assert!(find_build(&list, "nightly-2026-11-20-9425651").is_some());
        assert_said(&world, &format!("fallback=last-good reason={reason}"));
    }
}

#[test]
fn offline_the_game_list_is_the_saved_copy_without_asking_the_api() {
    let world = read_before(DAY - 1);
    world.serve([Served::Offline]);
    let list = feeds(&world, &no_api, |feeds| feeds.game()).unwrap();
    assert!(find_build(&list, "nightly-2026-11-20-9425651").is_some());
    assert_said(&world, "fallback=last-good reason=network");
    // The launcher list always tries GitHub before an old copy.
    let launcher = |feeds: &Feeds<'_>| feeds.launcher(CachePolicy::PreferCache);
    assert!(sample_launcher(
        &feeds(&world, &api_down, launcher).unwrap()
    ));
    assert_said(&world, "fallback=last-good reason=network");
}

#[test]
fn a_manual_launcher_check_never_uses_a_saved_index() {
    let world = read_before(60);
    world.serve([Served::Offline]);
    let asked = |repo: &str, policy: CachePolicy| {
        assert!(repo == LAUNCHER_REPO && policy == CachePolicy::Revalidate);
        newer(repo, CachePolicy::NotOlderThan(NOW))
    };
    let offer = offered_launcher(&world, CachePolicy::Revalidate, &asked);
    assert_eq!(offer.unwrap().unwrap().tag, NEWER_LAUNCHER);
    assert_said(&world, "fallback=github-api reason=network");
    world.serve([Served::Offline]);
    let offline = offered_launcher(&world, CachePolicy::Revalidate, &api_down);
    assert_eq!(
        offline.unwrap_err(),
        LauncherCheckError::Unavailable("answered 503".into())
    );
    assert_said(&world, "fallback=none reason=network");
    // A current index needs no API, and has nothing newer.
    world.serve([world.signed(&sample())]);
    let current = offered_launcher(&world, CachePolicy::Revalidate, &no_api);
    assert!(current.unwrap().is_none());
    assert!(world.lines().is_empty());
}

#[test]
fn an_index_without_this_launcher_repo_falls_back_to_github_api() {
    let world = World::new();
    let other_repo = with(|index| {
        for release in index["launcher"]["releases"].as_array_mut().unwrap() {
            if release["mirror"].is_object() {
                release["mirror"]["repository"] = "someone/other-launcher".into();
            }
        }
    });
    world.serve([world.signed(&other_repo)]);
    let asked = |repo: &str, policy: CachePolicy| {
        assert_eq!((repo, policy), (LAUNCHER_REPO, CachePolicy::PreferCache));
        Ok(vec![json!({"tag_name": NEWER_LAUNCHER, "assets": [{"name": LAUNCHER_FILE, "size": 1}]})])
    };
    let rows = feeds(&world, &asked, |feeds| feeds.launcher(CachePolicy::PreferCache)).unwrap();
    assert_eq!(rows[0]["tag_name"], NEWER_LAUNCHER);
}

/// The sample with [`NEWER_LAUNCHER`] in it, its `SHA256SUMS` said to be `sums`.
fn index_with_launcher(sums: &str) -> String {
    with(|index| {
        let release = &mut index["launcher"]["releases"][0];
        release["version"] = "99.0.0".into();
        release["mirror"]["tag"] = NEWER_LAUNCHER.into();
        release["sums"] = sums.into();
        release["assets"] = json!({LAUNCHER_FILE: 1});
    })
}

#[test]
fn a_launcher_offer_from_the_index_must_hold_the_checksums_the_index_names() {
    let world = World::new();
    let (.., digest) = signed_launcher(&world);
    let current = world.signed(&index_with_launcher(&digest));
    world.serve([current]);
    let offer = || offered_launcher(&world, CachePolicy::Revalidate, &no_api);
    let offered = offer().unwrap().unwrap();
    assert_eq!(offered.tag, NEWER_LAUNCHER);
    assert_eq!(offered.body, "Notes");
    assert_eq!(offered.indexed.unwrap().sums, digest);

    // The release was replaced after the index was read; asked again, the index agrees.
    let old = index_with_launcher(&"0".repeat(64));
    world.serve([
        world.signed(&old),
        world.signed(&index_with_launcher(&digest)),
    ]);
    assert_eq!(offer().unwrap().unwrap().tag, NEWER_LAUNCHER);

    world.serve([world.signed(&old), world.signed(&old)]);
    let LauncherCheckError::Unavailable(later) = offer().unwrap_err() else {
        panic!("a release being replaced is not a rejected one");
    };
    assert!(later.contains("Try again in a few minutes"), "{later}");
}

#[test]
fn a_usable_index_is_the_catalogue_and_a_failed_one_is_not() {
    let world = World::new();
    world.serve([world.signed(SAMPLE)]);
    let list = feeds(&world, &no_api, |feeds| feeds.game()).unwrap();
    let build = find_build(&list, "dev-2026-12-02-814d486").unwrap();
    assert!(build.target_commitish.unwrap().starts_with("814d486"));
    assert!(build.indexed.is_some());
    assert!(find_build(&list, "nightly-2026-11-20-9425651").is_some());
    assert!(find_build(&list, "nightly-2026-11-19").is_some());

    let world = World::new();
    world.serve([Served::Offline]);
    let failed = feeds(&world, &api_down, |feeds| feeds.game());
    assert_eq!(String::from(failed.unwrap_err()), "answered 503");
    assert_said(&world, "fallback=none reason=network serial=-");
}

#[test]
fn a_failed_index_with_a_partial_api_list_still_offers_the_update() {
    let Some(asset) = crate::backend::ASSET else {
        return;
    };
    let partial = |_: &str, policy: CachePolicy| {
        assert!(policy == CachePolicy::PreferCache);
        Ok(vec![
            json!({"tag_name": STABLE, "assets": [{"name": asset, "size": 1}]}),
        ])
    };
    let world = World::new();
    world.serve([Served::Offline]);
    let mut published = None;
    let updates = crate::backend::releases::releases_and_updates_with(
        || Ok(feeds(&world, &partial, |feeds| feeds.game())?),
        Vec::new,
        Some(Stable),
        || Ok(None),
        |releases| published = Some(releases.unwrap()),
    );
    assert_eq!(updates.sunrise.unwrap().tag, STABLE);
    assert_eq!(published.unwrap().len(), 1);
}

#[test]
fn an_exact_tag_the_list_lacks_is_asked_for_once_and_a_listed_one_never() {
    let listed = with_exact(vec![row(STABLE)], STABLE, no_request).unwrap();
    assert_eq!(listed.len(), 1);

    let asked = RefCell::new(Vec::new());
    let ask = |answer: Option<Value>| {
        with_exact(vec![row(STABLE)], DATED, |tag| {
            asked.borrow_mut().push(tag.to_owned());
            Ok(answer)
        })
    };
    assert_eq!(ask(Some(dated_row())).unwrap().len(), 2);
    assert_eq!(*asked.borrow(), [DATED]);
    assert_eq!(ask(None).unwrap().len(), 1, "absent on GitHub too");
    assert_eq!(ask(Some(row("26.3-0.2.0"))).unwrap().len(), 1);

    let offline = with_exact(Vec::new(), DATED, |_| Err(FeedError("offline".into())));
    assert_eq!(offline.unwrap_err(), FeedError("offline".into()));
}

#[test]
fn only_a_games_own_tag_reaches_an_api_address() {
    for tag in [
        "",
        "latest",
        "sdk-1",
        "v1.5.0",
        "../../user",
        "26.3-0.1.0?x",
    ] {
        assert!(with_exact(Vec::new(), tag, no_request).unwrap().is_empty());
        assert!(with_build(Vec::new(), tag, no_request).unwrap().is_empty());
    }
}

#[test]
fn an_unlisted_nightly_build_id_is_found_by_its_dated_tag() {
    let list = with_build(vec![row(STABLE)], NIGHTLY, |tag| {
        assert_eq!(tag, DATED);
        Ok(Some(dated_row()))
    })
    .unwrap();
    assert_eq!(
        find_build(&list, NIGHTLY).unwrap().nightly.as_deref(),
        Some(DATED)
    );
    // Under its build ID or its dated tag, a listed build needs no request.
    for tag in [NIGHTLY, DATED] {
        with_build(list.clone(), tag, no_request).unwrap();
    }
    assert_eq!(
        source_tag_of("nightly-2026-11-20-9425651"),
        "nightly-2026-11-20"
    );
    assert_eq!(source_tag_of(STABLE), STABLE);
}

#[test]
fn notes_come_from_the_releases_github_tag_while_it_still_holds_the_build() {
    let rolling = |title: &str| {
        let row = json!({"tag_name": "nightly-26.4", "name": title, "prerelease": true,
            "target_commitish": COMMIT, "assets": [], "body": "One\r\nTwo"});
        let noted = with_notes(release(NIGHTLY, Some("nightly-26.4")), |tag| {
            assert_eq!(tag, "nightly-26.4");
            Ok(Some(row))
        });
        noted.unwrap().body
    };
    assert_eq!(rolling("Nightly 26.4 2026-12-20 · 1a2b3c4"), "One\nTwo");
    assert_eq!(rolling("Nightly 26.4 2026-12-21 · 1a2b3c4"), "");
    assert_eq!(rolling("Something else"), "");
    let stable = |answer| with_notes(release(STABLE, None), |_| Ok(answer));
    let mut row = row(STABLE);
    row["body"] = "Notes".into();
    assert_eq!(stable(Some(row)).unwrap().body, "Notes");
    assert!(stable(None).unwrap_err().to_string().contains(STABLE));
}

#[test]
fn a_launcher_offer_gets_its_notes_once_and_stands_without_them() {
    let world = World::new();
    let noted = |release: Release, answer: &dyn Fn() -> Result<Option<Value>, FeedError>| {
        world.online(|index| {
            let feeds = Feeds {
                index,
                list: &no_api,
                release: &|_, _| answer(),
            };
            feeds.with_launcher_notes(release)
        })
    };
    let mut offer = release("v1.5.0", None);
    let never = || panic!("GitHub's own list came with its notes, an empty one included");
    assert_eq!(noted(offer.clone(), &never).body, "");
    offer.indexed = Some(sunrise_launcher_domain::IndexedBuild {
        sums: String::new(),
        sdk: sunrise_launcher_domain::IndexedSdk::Absent,
    });
    let offline = || Err(FeedError("offline".into()));
    let kept = noted(offer.clone(), &offline);
    assert_eq!((kept.tag.as_str(), kept.body.as_str()), ("v1.5.0", ""));
    let notes = || Ok(Some(json!({"tag_name": "v1.5.0", "body": "Notes"})));
    let kept = noted(offer, &notes);
    assert_eq!(kept.body, "Notes");
    assert_eq!(noted(kept, &never).body, "Notes");
}

#[test]
fn a_moved_nightly_is_still_followed_from_the_index() {
    let world = World::new();
    world.serve([world.signed(SAMPLE)]);
    let list = feeds(&world, &no_api, |feeds| feeds.game()).unwrap();
    let releases = game_releases_with(&list, &[Some("sunrise-linux-x86_64.tar.gz")]);
    let newest = Nightly.builds(&releases).next().unwrap();
    assert_eq!(newest.tag, "nightly-2026-11-20-9425651");
    assert_eq!(newest.nightly.as_deref(), Some("nightly"));
    assert!(newest.asset.is_some());
}
