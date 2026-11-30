use super::*;

fn listed(entries: &[(&str, i64)]) -> Vec<(PathBuf, i64)> {
    entries
        .iter()
        .map(|(path, when)| (PathBuf::from(path), *when))
        .collect()
}

#[test]
fn the_newest_copy_from_the_same_place_is_the_one_put_back() {
    let trash = listed(&[
        ("/home/me/saves/World", 1_000),
        ("/home/me/saves/Other", 2_050),
        ("/home/me/saves/World", 2_010),
        ("/home/me/saves/World", 2_003),
        ("/elsewhere/World", 2_100),
    ]);
    let world = Trashed::at(PathBuf::from("/home/me/saves/World"), 2_000);
    assert_eq!(pick(&trash, &world, &[]), Some(2));
    // Taken for another item already, the next newest is next.
    assert_eq!(pick(&trash, &world, &[2]), Some(3));
}

#[test]
fn a_copy_sent_before_the_launcher_sent_it_is_not_it() {
    let trash = listed(&[
        ("/home/me/saves/World", 1_000),
        ("/home/me/saves/World", 1_996),
    ]);
    let world = Trashed::at(PathBuf::from("/home/me/saves/World"), 2_000);
    // A few seconds early is the trash's clock; far earlier is an older deletion.
    assert_eq!(pick(&trash, &world, &[]), Some(1));
    let later = Trashed::at(PathBuf::from("/home/me/saves/World"), 3_000);
    assert_eq!(pick(&trash, &later, &[]), None);
    let gone = Trashed::at(PathBuf::from("/home/me/saves/Gone"), 0);
    assert_eq!(pick(&trash, &gone, &[]), None);
}

#[test]
fn a_profile_is_found_by_its_name_in_any_private_folder_of_its_root() {
    let trash = listed(&[
        ("/game/.retired/tmpA/survival", 500),
        ("/game/.retired/tmpB/survival", 600),
        ("/game/.retired/tmpC/creative", 700),
        ("/game/instances/survival", 800),
        ("/game/.retired/tmpD/deeper/survival", 900),
    ]);
    let profile = Trashed {
        origin: Origin::Inside {
            root: PathBuf::from("/game/.retired"),
            name: OsString::from("survival"),
        },
        home: PathBuf::from("/game/instances/survival"),
        since: 400,
    };
    assert_eq!(pick(&trash, &profile, &[]), Some(1));
}

#[test]
fn a_test_runs_trash_folder_gives_back_its_last_copy() {
    let root = std::env::temp_dir().join(format!("sunrise-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, bin) = (root.join("home"), root.join("trash"));
    std::fs::create_dir_all(&home).unwrap();
    let shot = home.join("shot.png");
    std::fs::write(&shot, b"1").unwrap();
    super::super::to_folder(&shot, &bin).unwrap();
    std::fs::write(&shot, b"2").unwrap();
    super::super::to_folder(&shot, &bin).unwrap();
    let item = Trashed::at(shot.clone(), 0);
    from_folder(&item, &bin).unwrap();
    assert_eq!(std::fs::read(&shot).unwrap(), b"2");
    // Nothing is overwritten: the older copy stays in the trash.
    assert_eq!(
        from_folder(&item, &bin),
        Err(RestoreError::Occupied(shot.clone()))
    );
    assert_eq!(std::fs::read(bin.join("shot.png")).unwrap(), b"1");
    std::fs::remove_file(&shot).unwrap();
    from_folder(&item, &bin).unwrap();
    assert_eq!(std::fs::read(&shot).unwrap(), b"1");
    assert_eq!(
        from_folder(&item, &bin),
        Err(RestoreError::Missing(shot.clone()))
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_the_name_or_a_numbered_copy_of_it_counts() {
    assert_eq!(copy_number("World", "World"), Some(1));
    assert_eq!(copy_number("World 3", "World"), Some(3));
    assert_eq!(copy_number("World 1", "World"), None);
    assert_eq!(copy_number("World two", "World"), None);
    assert_eq!(copy_number("Worlds", "World"), None);
}
