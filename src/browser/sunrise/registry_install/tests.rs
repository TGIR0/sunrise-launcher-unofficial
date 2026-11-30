use super::*;
use sunrise_launcher_smod::Package;

#[test]
fn a_served_package_comes_on_with_its_host_and_goes_off_when_the_host_is_removed() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let write = |dir: &str, id: &str, side: &str, extra: &str, files: &[(&str, &[u8])]| {
        let body =
            format!("id='{id}'\nname='{id}'\nversion='1.0.0'\napi='0.2'\nside='{side}'\n{extra}");
        fs::create_dir_all(home.join(dir)).unwrap();
        fs::write(
            home.join(dir).join(format!("{id}.smod")),
            Package::write_files(&body, files).unwrap(),
        )
        .unwrap();
    };
    let native = |serves: bool| {
        format!(
            "[native]\ngame='26.3'\nsunrise='{}'\nserves_content={serves}\n",
            "a".repeat(40)
        )
    };
    let crate_files: &[(&str, &[u8])] = &[
        (
            "Cargo.toml",
            b"[package]\nname='java_host'\nversion='1.0.0'\n",
        ),
        ("src/lib.rs", b"fn host() {}"),
    ];
    write(
        mod_list::MODS_DIR,
        "runes",
        "both",
        "served_by='java_host'\n",
        &[],
    );
    write(
        crate::native_mods::INSTALLED,
        "java_host",
        "both",
        &native(true),
        crate_files,
    );

    // Off host: the served package can't come on alone, but can in one batch with it.
    let alone = check_activation(home, None, &["runes"]).unwrap_err();
    assert!(alone.contains("java_host"), "{alone}");
    check_activation(home, None, &["runes", "java_host"]).unwrap();

    // A native mod that doesn't opt in to serving content is no host.
    write(
        crate::native_mods::INSTALLED,
        "java_host",
        "both",
        &native(false),
        crate_files,
    );
    assert!(check_activation(home, None, &["runes", "java_host"]).is_err());

    // A host must run everywhere the package it serves must: a client-only host can't serve both.
    write(
        crate::native_mods::INSTALLED,
        "java_host",
        "client",
        &native(true),
        crate_files,
    );
    let uncovered = check_activation(home, None, &["runes", "java_host"]).unwrap_err();
    assert!(uncovered.contains("can't serve"), "{uncovered}");

    // Removing the host takes its enabled served package with it.
    write(
        crate::native_mods::INSTALLED,
        "java_host",
        "both",
        &native(true),
        crate_files,
    );
    let present = inventory(home).unwrap();
    let enabled: BTreeSet<String> = ["runes".into(), "java_host".into()].into();
    let gone = mutations::unavailable_with(&present, &enabled, &["java_host".into()].into());
    assert!(gone.contains("runes"), "{gone:?}");
}

#[test]
fn remove_forgets_missing_file_row_and_toggle_while_refusing_unverified_present_file() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let manifest_path = home.join(installed::MANIFEST);
    let rows = serde_json::json!({
        "entries": [
            {
                "source": "sunrise",
                "project": "ironfurnaces",
                "slug": "ironfurnaces",
                "title": "Iron Furnaces",
                "kind": "mod",
                "version": "1.0.0",
                "number": "1.0.0",
                "file": format!("{}/ironfurnaces.smod", crate::native_mods::INSTALLED),
                "checksum": format!("SHA-256:{}", "a".repeat(64)),
                "page": "",
                "dependency": false,
            }
        ]
    });
    fs::write(&manifest_path, serde_json::to_vec(&rows).unwrap()).unwrap();
    fs::write(
        home.join(sunrise_launcher_smod::mod_list::FILE),
        "mod.ironfurnaces:false\nmod.other:true\n",
    )
    .unwrap();

    // If a non-package file occupies the path, Remove still refuses as unverified.
    let occupied = home
        .join(crate::native_mods::INSTALLED)
        .join("ironfurnaces.smod");
    fs::create_dir_all(occupied.parent().unwrap()).unwrap();
    fs::write(&occupied, b"not a valid archive").unwrap();
    let empty = Inventory::new();
    let err = mutations::stage_removal(home, home, None, ["ironfurnaces"], &empty)
        .err()
        .expect("occupied path must refuse");
    assert!(
        err.to_string().contains("Nothing was removed"),
        "unexpected error: {err}"
    );
    fs::remove_file(&occupied).unwrap();

    // Once the file is genuinely gone, Remove forgets the browser row and toggle.
    let present = inventory(home).unwrap();
    let staged = mutations::stage_removal(home, home, None, ["ironfurnaces"], &present).unwrap();
    assert_eq!(staged.archives.len(), 1);
    assert_eq!(staged.archives[0].target.id, "ironfurnaces");
    assert_eq!(staged.archives[0].target.name, "Iron Furnaces");
    mod_list::set_all_enabled(home, &["ironfurnaces"], false).unwrap();

    let after = Document::read(home).unwrap();
    assert!(after.row("ironfurnaces").unwrap().is_none());
    let toggles = mod_list::selection_text(home);
    assert!(!toggles.contains("mod.ironfurnaces"), "{toggles}");
    assert!(toggles.contains("mod.other:true"), "{toggles}");
}

#[test]
fn sequential_remove_removes_each_mod_including_missing_and_present() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let mods_dir = home.join(mod_list::MODS_DIR);
    fs::create_dir_all(&mods_dir).unwrap();
    let make_mod = |id: &str| {
        let body = format!(
            "id='{id}'\nname='{id}'\nversion='1.0.0'\napi='0.2'\nside='both'\ncapabilities=['registries']\n"
        );
        let bytes = Package::write_files(&body, &[]).unwrap();
        fs::write(mods_dir.join(format!("{id}.smod")), &bytes).unwrap();
        index::sha256(&bytes)
    };
    let alpha_sha = make_mod("alpha");
    let beta_sha = make_mod("beta");
    let rows = serde_json::json!({
        "entries": [
            {
                "source": "sunrise",
                "project": "alpha",
                "slug": "alpha",
                "title": "Alpha",
                "kind": "mod",
                "version": "1.0.0",
                "number": "1.0.0",
                "file": format!("{}/alpha.smod", mod_list::MODS_DIR),
                "checksum": format!("SHA-256:{alpha_sha}"),
                "page": "",
                "dependency": false,
            },
            {
                "source": "sunrise",
                "project": "beta",
                "slug": "beta",
                "title": "Beta",
                "kind": "mod",
                "version": "1.0.0",
                "number": "1.0.0",
                "file": format!("{}/beta.smod", mod_list::MODS_DIR),
                "checksum": format!("SHA-256:{beta_sha}"),
                "page": "",
                "dependency": false,
            },
            {
                "source": "sunrise",
                "project": "ghost",
                "slug": "ghost",
                "title": "Ghost",
                "kind": "mod",
                "version": "1.0.0",
                "number": "1.0.0",
                "file": format!("{}/ghost.smod", crate::native_mods::INSTALLED),
                "checksum": format!("SHA-256:{}", "b".repeat(64)),
                "page": "",
                "dependency": false,
            },
        ]
    });
    fs::write(
        home.join(installed::MANIFEST),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    fs::write(
        home.join(sunrise_launcher_smod::mod_list::FILE),
        "mod.alpha:true\nmod.beta:true\nmod.ghost:false\n",
    )
    .unwrap();

    for id in ["alpha", "ghost", "beta"] {
        let present = inventory(home).unwrap();
        let staged = mutations::stage_removal(home, home, None, [id], &present).unwrap();
        assert_eq!(staged.archives.len(), 1);
        mod_list::set_all_enabled(home, &[id], false).unwrap();
    }

    assert!(!mods_dir.join("alpha.smod").exists());
    assert!(!mods_dir.join("beta.smod").exists());
    let after = Document::read(home).unwrap();
    assert!(after.rows.entries.is_empty());
    assert_eq!(mod_list::selection_text(home), "");
}
