use super::{valid_counter, Counted};

const COLLECTION: &str =
    "https://github.com/sunrise-org/sunrise-mods/releases/download/install-counters/collection-Qm4tZ81c";
const PROJECT: &str =
    "https://github.com/sunrise-org/sunrise-mods/releases/download/install-counters/project-Ab3dE9xQ";

#[test]
fn accepts_its_own_counter() {
    assert!(valid_counter(Counted::Collection, "Qm4tZ81c", COLLECTION));
    assert!(valid_counter(Counted::Project, "Ab3dE9xQ", PROJECT));
}

#[test]
fn refuses_another_ones_counter() {
    assert!(!valid_counter(Counted::Collection, "Zz9yX87w", COLLECTION));
    assert!(!valid_counter(Counted::Collection, "Qm4tZ81", COLLECTION));
    // A project's counter never counts a collection of the same id, nor the other way round.
    let as_project = COLLECTION.replace("collection-", "project-");
    assert!(!valid_counter(Counted::Collection, "Qm4tZ81c", &as_project));
    assert!(!valid_counter(Counted::Project, "Qm4tZ81c", COLLECTION));
}

#[test]
fn refuses_another_host_or_plain_http() {
    let host = COLLECTION.replace("https://github.com/", "https://example.com/");
    assert!(!valid_counter(Counted::Collection, "Qm4tZ81c", &host));
    let lookalike = COLLECTION.replace("github.com/", "github.com.example.com/");
    assert!(!valid_counter(Counted::Collection, "Qm4tZ81c", &lookalike));
    let http = COLLECTION.replace("https://", "http://");
    assert!(!valid_counter(Counted::Collection, "Qm4tZ81c", &http));
}

#[test]
fn refuses_whitespace_and_odd_paths() {
    let id = "Qm4tZ81c";
    let space = COLLECTION.replace("sunrise-mods", "sunrise mods");
    assert!(!valid_counter(Counted::Collection, id, &space));
    assert!(!valid_counter(
        Counted::Collection,
        id,
        &format!("{COLLECTION}\n")
    ));
    assert!(!valid_counter(
        Counted::Collection,
        id,
        &format!(" {COLLECTION}")
    ));
    let deep = COLLECTION.replace("sunrise-org/", "sunrise-org/extra/");
    assert!(!valid_counter(Counted::Collection, id, &deep));
    let long = COLLECTION.replace("sunrise-mods", &"a".repeat(300));
    assert!(!valid_counter(Counted::Collection, id, &long));
    let query = format!("{COLLECTION}?x=1");
    assert!(!valid_counter(Counted::Collection, id, &query));
}
