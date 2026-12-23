use super::*;
use crate::instances::Channel::{Nightly, Stable};
use serde_json::json;
use std::cell::RefCell;

const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
const STABLE: &str = "26.3-0.1.0";
const NIGHTLY: &str = "nightly-26.4-2026-12-20-1a2b3c4";
const DATED: &str = "nightly-26.4-2026-12-20";

fn sample() -> ReleaseIndex {
    let text =
        include_str!("../../../../crates/release-verify/tests/release-index/release-index.json");
    serde_json::from_str(text).unwrap()
}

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

fn no_api() -> Result<Vec<Value>, FeedError> {
    panic!("the index answers without the API")
}

#[test]
fn a_usable_index_is_the_catalogue_and_a_failed_one_is_not() {
    let list = game_rows_or(Ok::<_, ()>(sample()), no_api).unwrap();
    let build = find_build(&list, "dev-2026-12-02-814d486").unwrap();
    assert!(build.target_commitish.unwrap().starts_with("814d486"));
    assert!(build.indexed.is_some());
    assert!(find_build(&list, "nightly-2026-11-20-9425651").is_some());
    assert!(find_build(&list, "nightly-2026-11-19").is_some());
    let api = game_rows_or(Err(()), || Ok(vec![row(STABLE)])).unwrap();
    assert!(find_build(&api, STABLE).unwrap().indexed.is_none());
    let failed = game_rows_or(Err(()), || Err(FeedError("offline".into())));
    assert_eq!(String::from(failed.unwrap_err()), "offline");
}

#[test]
fn a_failed_index_with_a_partial_api_list_still_offers_the_update() {
    let Some(asset) = crate::backend::ASSET else {
        return;
    };
    let partial = json!({"tag_name": STABLE, "assets": [{"name": asset, "size": 1}]});
    let mut published = None;
    let updates = crate::backend::releases::releases_and_updates_with(
        || Ok(game_rows_or(Err(()), || Ok(vec![partial]))?),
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
fn notes_come_from_the_releases_github_tag() {
    let noted = with_notes(release(NIGHTLY, Some("nightly-26.4")), |tag| {
        assert_eq!(tag, "nightly-26.4");
        Ok(Some(json!({"body": "One\r\nTwo"})))
    });
    assert_eq!(noted.unwrap().body, "One\nTwo");
    let stable = with_notes(release(STABLE, None), |tag| {
        assert_eq!(tag, STABLE);
        Ok(None)
    });
    assert!(stable.unwrap_err().to_string().contains(STABLE));
}

#[test]
fn a_manual_launcher_check_never_uses_a_saved_index() {
    let picked = |policy| launcher_index(policy, || "saved or fresh", || "fresh");
    assert_eq!(picked(CachePolicy::Revalidate), "fresh");
    assert_eq!(picked(CachePolicy::PreferCache), "saved or fresh");

    let feed = launcher_feed_from(Ok::<_, ()>(sample()), no_api).unwrap();
    assert!(feed.indexed);
    assert_eq!(feed.rows[0]["tag_name"], "v1.5.0");
    let feed = launcher_feed_from(Err(()), || Ok(vec![row("v9.9.9")])).unwrap();
    assert!(!feed.indexed);
    assert_eq!(feed.rows[0]["tag_name"], "v9.9.9");
    let offline = launcher_feed_from(Err(()), || Err(FeedError("offline".into())));
    assert_eq!(offline.err(), Some(FeedError("offline".into())));
}

#[test]
fn a_launcher_offer_gets_its_notes_once_and_stands_without_them() {
    let feed = |indexed| LauncherFeed {
        rows: Vec::new(),
        indexed,
    };
    let offer = || release("v1.5.0", None);
    let noted = feed(true).with_notes_from(offer(), |tag| {
        assert_eq!(tag, "v1.5.0");
        Ok(Some(json!({"body": "Notes"})))
    });
    assert_eq!(noted.body, "Notes");
    let kept = feed(true).with_notes_from(offer(), |_| Err(FeedError("offline".into())));
    assert_eq!((kept.tag.as_str(), kept.body.as_str()), ("v1.5.0", ""));
    // GitHub's own list came with its notes, an empty one included.
    feed(false).with_notes_from(offer(), no_request);
    feed(true).with_notes_from(noted, no_request);
}

#[test]
fn a_moved_nightly_is_still_followed_from_the_index() {
    let list = game_rows_or(Ok::<_, ()>(sample()), no_api).unwrap();
    let releases = game_releases_with(&list, &[Some("sunrise-linux-x86_64.tar.gz")]);
    let newest = Nightly.builds(&releases).next().unwrap();
    assert_eq!(newest.tag, "nightly-2026-11-20-9425651");
    assert_eq!(newest.nightly.as_deref(), Some("nightly"));
    assert!(newest.asset.is_some());
}
