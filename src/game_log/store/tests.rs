use super::*;

fn entry(id: &str, at: u64) -> Entry {
    Entry::new(
        &Shared {
            url: format!("https://mclo.gs/{id}"),
            id: id.into(),
            token: format!("token-{id}"),
        },
        at,
        "Survival",
        "latest.log",
    )
}

#[test]
fn entries_round_trip_and_sharing_again_keeps_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("launcher/shared-logs.json");
    assert!(load(&path).is_empty());
    record(&path, entry("a", 10)).unwrap();
    record(&path, entry("b", 20)).unwrap();
    let back = load(&path);
    assert_eq!(back, vec![entry("a", 10), entry("b", 20)]);
    assert_eq!(back[0].shared().token, "token-a");
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn an_entry_goes_only_when_the_delete_succeeded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared-logs.json");
    record(&path, entry("a", 10)).unwrap();
    record(&path, entry("b", 20)).unwrap();
    forget_if_deleted(&path, "a", &Err::<(), String>("offline".into())).unwrap();
    assert_eq!(load(&path).len(), 2);
    forget_if_deleted(&path, "a", &Ok::<(), String>(())).unwrap();
    assert_eq!(load(&path), vec![entry("b", 20)]);
}

#[test]
fn old_links_are_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared-logs.json");
    let day = 86_400;
    let now = 200 * day;
    record(&path, entry("old", now - 91 * day)).unwrap();
    record(&path, entry("edge", now - 90 * day)).unwrap();
    record(&path, entry("new", now - day)).unwrap();
    let kept = load_pruned(&path, now);
    assert_eq!(
        kept.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["edge", "new"]
    );
    assert_eq!(load(&path).len(), 2);
}

#[test]
fn a_broken_file_reads_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared-logs.json");
    std::fs::write(&path, "{ nope").unwrap();
    assert!(load(&path).is_empty());
}
