use super::*;
use crate::instances::Channel::{Dev, Nightly, Stable};
use sunrise_launcher_domain::GameLine;

#[test]
fn game_releases_accepts_multiline_tags_and_rejects_mismatches() {
    let asset = "sunrise-linux-x86_64.tar.gz";
    let files = serde_json::json!([{"name": asset, "size": 1}]);
    let commit_264 = "1a2b3c4000000000000000000000000000000002";
    let commit_2641 = "2b3c4d5000000000000000000000000000000003";
    let list = serde_json::json!([
        {"tag_name": "nightly", "name": "Nightly 2026-12-20 · 0c02067", "prerelease": true, "assets": files},
        {"tag_name": "nightly-26.4", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "target_commitish": commit_264, "assets": files},
        {"tag_name": "nightly-26.4.1", "name": "Nightly 26.4.1 2026-12-20 · 2b3c4d5", "prerelease": true, "target_commitish": commit_2641, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-20", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
        {"tag_name": "nightly-26.4", "name": "Nightly 26.3 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
        {"tag_name": "nightly-26.4", "name": "Nightly 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
        {"tag_name": "dev-26.4-2026-12-20-1a2b3c4", "name": "Dev 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "target_commitish": commit_264, "assets": files},
        {"tag_name": "dev-26.4-2026-12-20-1a2b3c4", "name": "Dev 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "target_commitish": commit_2641, "assets": files},
        {"tag_name": "26.3-0.1.0", "assets": files},
        {"tag_name": "26.4-0.1.0", "target_commitish": commit_264, "assets": files},
        {"tag_name": "26.4.1-0.1.0", "target_commitish": commit_2641, "assets": files},
    ]);
    let releases = game_releases_with(list.as_array().unwrap(), &[Some(asset)]);
    let tags: Vec<&str> = releases.iter().map(|r| r.tag.as_str()).collect();
    assert!(tags.contains(&"nightly-2026-12-20-0c02067"));
    assert!(tags.contains(&"nightly-26.4-2026-12-20-1a2b3c4"));
    assert!(tags.contains(&"nightly-26.4.1-2026-12-20-2b3c4d5"));
    assert!(tags.contains(&"dev-26.4-2026-12-20-1a2b3c4"));
    assert!(tags.contains(&"26.3-0.1.0"));
    assert!(tags.contains(&"26.4-0.1.0"));
    assert!(tags.contains(&"26.4.1-0.1.0"));
    assert_eq!(tags.len(), 7, "{tags:?}");
    let n264 = releases
        .iter()
        .find(|r| r.tag == "nightly-26.4-2026-12-20-1a2b3c4")
        .unwrap();
    assert_eq!(n264.nightly.as_deref(), Some("nightly-26.4"));
    assert_eq!(n264.target_commitish.as_deref(), Some(commit_264));
    assert!(!n264.prerelease);
}

#[test]
fn sunrise_update_isolates_game_lines() {
    let asset = "sunrise-linux-x86_64.tar.gz";
    let files = serde_json::json!([{"name": asset, "size": 1}]);
    let list = serde_json::json!([
        {"tag_name": "26.3-0.1.1", "assets": files},
        {"tag_name": "26.4-0.1.0", "assets": files},
        {"tag_name": "nightly", "name": "Nightly 2026-12-20 · 0c02067", "prerelease": true, "assets": files},
        {"tag_name": "nightly-26.4", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
        {"tag_name": "dev-26.4-2026-12-20-1a2b3c4", "name": "Dev 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
    ]);
    let releases = game_releases_with(list.as_array().unwrap(), &[Some(asset)]);
    let l263 = GameLine::parse("26.3").unwrap();
    let l264 = GameLine::parse("26.4").unwrap();
    assert!(sunrise_update(&releases, &["26.3-0.1.1".into()], Stable).is_none());
    assert_eq!(
        sunrise_update(&releases, &["26.3-0.1.0".into()], Stable).map(|r| r.tag.as_str()),
        Some("26.3-0.1.1")
    );
    assert_eq!(
        sunrise_update_for_line(&releases, &["26.3-0.1.1".into()], &l264, Stable)
            .map(|r| r.tag.as_str()),
        Some("26.4-0.1.0")
    );
    assert_eq!(
        sunrise_update_for_line(&releases, &[], &l263, Nightly).map(|r| r.tag.as_str()),
        Some("nightly-2026-12-20-0c02067")
    );
    assert_eq!(
        sunrise_update_for_line(&releases, &[], &l264, Nightly).map(|r| r.tag.as_str()),
        Some("nightly-26.4-2026-12-20-1a2b3c4")
    );
    assert_eq!(
        sunrise_update_for_line(&releases, &[], &l264, Dev).map(|r| r.tag.as_str()),
        Some("dev-26.4-2026-12-20-1a2b3c4")
    );
    // Without a 26.3 build, default update and latest_for_line never jump to 26.4.
    let only_264 = game_releases_with(
        serde_json::json!([
            {"tag_name": "26.4-0.1.0", "assets": files},
            {"tag_name": "nightly-26.4", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "assets": files},
        ])
        .as_array()
        .unwrap(),
        &[Some(asset)],
    );
    assert!(sunrise_update(&only_264, &[], Stable).is_none());
    assert!(sunrise_update(&only_264, &[], Nightly).is_none());
    assert!(sunrise_update_for_line(&only_264, &[], &l263, Stable).is_none());
    assert!(latest_for_line(&l263, Stable, &only_264).is_none());
    assert_eq!(
        latest_for_line(&l264, Stable, &only_264).map(|r| r.tag.as_str()),
        Some("26.4-0.1.0")
    );
}

#[test]
fn dated_nightly_stays_out_of_follow_but_resolves_for_exact_install() {
    let asset = "sunrise-linux-x86_64.tar.gz";
    let files = serde_json::json!([{"name": asset, "size": 1}]);
    let commit_264 = "1a2b3c4000000000000000000000000000000002";
    let commit_other = "0c02067000000000000000000000000000000001";
    // Feed has ONLY dated Nightlies (no rolling `nightly-26.4` row).
    let list = serde_json::json!([
        {"tag_name": "nightly-26.4-2026-12-20", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "target_commitish": commit_264, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-19", "name": "Nightly 26.4 2026-12-20 · 1a2b3c4", "prerelease": true, "target_commitish": commit_264, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-18", "name": "Nightly 26.3 2026-12-18 · 0c02067", "prerelease": true, "target_commitish": commit_other, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-17", "name": "Nightly 2026-12-17 · 1a2b3c4", "prerelease": true, "target_commitish": commit_264, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-16", "name": "Nightly 26.4 2026-12-16 · 1a2b3c4", "prerelease": true, "target_commitish": commit_other, "assets": files},
        {"tag_name": "nightly-26.4-2026-12-15", "name": "Nightly 26.4", "published_at": "2026-12-15T00:00:00Z", "prerelease": true, "assets": files},
    ]);
    let entries = list.as_array().unwrap();
    assert!(game_releases_with(entries, &[Some(asset)]).is_empty());
    let exact = exact_game_releases_with(entries, &[Some(asset)]);
    assert_eq!(exact.len(), 1, "{exact:?}");
    assert_eq!(exact[0].tag, "nightly-26.4-2026-12-20-1a2b3c4");
    assert_eq!(exact[0].nightly.as_deref(), Some("nightly-26.4-2026-12-20"));
    assert_eq!(exact[0].target_commitish.as_deref(), Some(commit_264));
    assert!(!exact[0].prerelease);
    assert_eq!(
        super::super::release_selection::by_tag(&exact, "nightly-26.4-2026-12-20-1a2b3c4")
            .map(|r| r.nightly.as_deref()),
        Some(Some("nightly-26.4-2026-12-20"))
    );
    assert_eq!(
        super::super::release_selection::by_tag(&exact, "nightly-26.4-2026-12-20")
            .map(|r| r.tag.as_str()),
        Some("nightly-26.4-2026-12-20-1a2b3c4")
    );
}

const TARGET: &str = "x86_64-unknown-linux-gnu";

fn sdk_only(tag: &str, sdk: Option<serde_json::Value>) -> serde_json::Value {
    let mut row = serde_json::json!({
        "tag_name": tag, "name": tag, "assets": [{"name": sunrise_launcher_sdk::INDEX, "size": 1}],
    });
    if let Some(sdk) = sdk {
        row["indexed"] = serde_json::json!({"sums": "ab", "sdk": sdk});
    }
    row
}

fn sdk_releases(rows: &[serde_json::Value]) -> Vec<Release> {
    let mut releases = game_releases_with(rows, &[Some(sunrise_launcher_sdk::INDEX)]);
    for release in &mut releases {
        apply_indexed_offer(release, TARGET);
    }
    releases
}

fn offered(releases: &[Release]) -> Vec<&str> {
    releases
        .iter()
        .filter(|r| r.asset.is_some())
        .map(|r| r.tag.as_str())
        .collect()
}

#[test]
fn indexed_sdk_offers_need_no_request_and_only_a_differing_build_is_checked() {
    let mut releases = sdk_releases(&[
        sdk_only("26.3-0.1.4", Some(serde_json::json!({"targets": [TARGET]}))),
        sdk_only(
            "26.3-0.1.3",
            Some(serde_json::json!({"targets": ["aarch64-apple-darwin"]})),
        ),
        sdk_only("26.3-0.1.2", Some("absent".into())),
        sdk_only("26.3-0.1.1", Some("unresolved".into())),
    ]);
    assert_eq!(offered(&releases), ["26.3-0.1.4", "26.3-0.1.1"]);
    assert_eq!(offered(&static_only_offers(&releases)), ["26.3-0.1.4"]);
    let asked = std::sync::Mutex::new(Vec::new());
    assert!(check_sdk_offers_with(&mut releases, |release| {
        asked.lock().unwrap().push(release.tag.clone());
        true
    }));
    assert_eq!(*asked.lock().unwrap(), ["26.3-0.1.1"]);
    assert_eq!(offered(&releases), ["26.3-0.1.4", "26.3-0.1.1"]);
    assert!(!check_sdk_offers_with(&mut releases, |_| false));
    assert_eq!(offered(&releases), ["26.3-0.1.4"]);
    assert!(!check_sdk_offers_with(&mut releases, |_| panic!(
        "nothing is left to check"
    )));
}

#[test]
fn a_build_that_needs_a_newer_launcher_is_not_offered_or_asked_about() {
    let settings = Settings::default();
    let tag = "26.3-0.1.0";
    let list = [sdk_only(tag, Some("needs_newer_launcher".into()))];
    let (releases, target) = game_releases_candidates(&list, &settings);
    assert!(offered(&releases).is_empty());
    assert!(!is_sdk_candidate(&releases[0]));
    // An explicit install still has the offer, so the release itself can say what it needs.
    let explicit = explicit_candidate(&list, tag, &settings).unwrap();
    assert_eq!(explicit.asset.is_some(), target.is_some());
}

#[test]
fn a_static_archive_stays_offered_whatever_the_index_says_of_its_sdk() {
    let asset = "sunrise-linux-x86_64.tar.gz";
    let mut row = sdk_only("26.3-0.1.0", Some("absent".into()));
    row["assets"][0]["name"] = asset.into();
    let mut releases = game_releases_with(&[row], &[Some(asset)]);
    apply_indexed_offer(&mut releases[0], TARGET);
    assert!(releases[0].asset.is_some());
}

#[test]
fn unindexed_sdk_checks_are_capped_and_reach_every_line_before_a_second_build() {
    let dev = |line: &str, day: u32| {
        let mut row = sdk_only(&format!("dev-{line}-2026-12-{day}-1a2b3c4"), None);
        row["name"] = format!("Dev {line} 2026-12-{day} · 1a2b3c4").into();
        row["prerelease"] = true.into();
        row
    };
    let mut rows: Vec<_> = (10..20).map(|day| dev("26.4", day)).collect();
    rows.extend(["26.4-0.1.1", "26.4-0.1.0", "26.3-0.1.0"].map(|tag| sdk_only(tag, None)));
    let mut releases = sdk_releases(&rows);
    assert_eq!(releases.len(), 13);
    let asked = std::sync::atomic::AtomicUsize::new(0);
    assert!(check_sdk_offers_with(&mut releases, |_| {
        asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }));
    assert_eq!(asked.into_inner(), MAX_SDK_CHECKS);
    let mut left = offered(&releases);
    left.sort_unstable();
    assert_eq!(
        left,
        [
            "26.3-0.1.0",
            "26.4-0.1.0",
            "26.4-0.1.1",
            "dev-26.4-2026-12-19-1a2b3c4"
        ]
    );
}

#[test]
fn a_malformed_index_part_leaves_the_release_to_be_checked() {
    let releases = sdk_releases(&[sdk_only("26.3-0.1.0", Some("surprise".into()))]);
    assert!(releases[0].indexed.is_none());
    assert!(is_sdk_candidate(&releases[0]));
}
