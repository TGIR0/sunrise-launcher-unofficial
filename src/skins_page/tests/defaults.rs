//! The game's default skins, read from a client jar built here in memory.

use super::*;
use std::io::{Cursor, Write};

const PLAYER: &str = "assets/minecraft/textures/entity/player";

/// An entry of a jar.
fn entry(path: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    (path.to_owned(), bytes.to_vec())
}

/// A jar holding `entries` (path and bytes).
fn jar(entries: Vec<(String, Vec<u8>)>) -> Cursor<Vec<u8>> {
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in entries {
        zip.start_file(path, options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    Cursor::new(zip.finish().unwrap().into_inner())
}

fn names(read: &[JarSkin]) -> Vec<(&str, bool)> {
    read.iter()
        .map(|(name, slim, _)| (name.as_str(), *slim))
        .collect()
}

#[test]
fn the_current_layout_gives_each_skin_in_both_arms() {
    let read = read_default_skins(jar(vec![
        entry(&format!("{PLAYER}/wide/steve.png"), b"wide steve"),
        entry(&format!("{PLAYER}/slim/steve.png"), b"slim steve"),
        entry(&format!("{PLAYER}/slim/alex.png"), b"slim alex"),
        entry(&format!("{PLAYER}/wide/nobody.png"), b"not a default"),
        // The old files beside the new ones aren't read.
        entry("assets/minecraft/textures/entity/steve.png", b"old steve"),
        entry("net/minecraft/client/Main.class", b"code"),
    ]))
    .unwrap();
    assert_eq!(
        names(&read),
        [("steve", false), ("steve", true), ("alex", true)]
    );
    assert_eq!(read[1].2, b"slim steve");
    let skins = DefaultSkin::gather(read);
    assert_eq!(skins.len(), 2);
    assert_eq!(skins[0].name, "steve");
    assert_eq!(skins[0].only_arms(), None);
    assert_eq!(skins[0].png(true).unwrap().as_slice(), b"slim steve");
    assert_eq!(skins[0].png(false).unwrap().as_slice(), b"wide steve");
    // Alex has slim arms only here: drawn with them whatever the arms asked.
    assert_eq!(skins[1].only_arms(), Some(true));
    assert_eq!(skins[1].png(false).unwrap().as_slice(), b"slim alex");
}

#[test]
fn the_old_layout_gives_steve_wide_and_alex_slim() {
    let read = read_default_skins(jar(vec![
        entry("assets/minecraft/textures/entity/alex.png", b"old alex"),
        entry("assets/minecraft/textures/entity/steve.png", b"old steve"),
    ]))
    .unwrap();
    assert_eq!(names(&read), [("steve", false), ("alex", true)]);
    let skins = DefaultSkin::gather(read);
    assert_eq!(skins[0].only_arms(), Some(false));
    assert_eq!(skins[1].only_arms(), Some(true));
    assert_eq!(skins[1].png(true).unwrap().as_slice(), b"old alex");
}

#[test]
fn a_jar_without_skins_has_none_and_a_picture_too_big_is_left_out() {
    let big = vec![0u8; sunrise_launcher::account::skins::MAX_SKIN + 1];
    let read = read_default_skins(jar(vec![
        entry(&format!("{PLAYER}/wide/steve.png"), &big),
        entry("pack.mcmeta", b"{}"),
    ]))
    .unwrap();
    assert!(read.is_empty());
    assert!(read_default_skins(Cursor::new(b"not a zip".to_vec())).is_err());
}

#[test]
fn the_client_jar_is_in_the_own_store_for_a_plain_version_only() {
    let data = Path::new("data");
    assert_eq!(
        client_jar(data, "1.21.4"),
        Some(PathBuf::from("data/minecraft/versions/1.21.4/1.21.4.jar"))
    );
    for odd in ["", ".", "..", "../x", "a/b", "a\\b"] {
        assert_eq!(client_jar(data, odd), None, "{odd:?}");
    }
}
