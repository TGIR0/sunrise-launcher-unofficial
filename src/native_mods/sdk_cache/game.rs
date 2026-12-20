//! Install the two signed SDK slices that make up a playable game without a Rust toolchain.
use super::*;
use crate::backend::installation::VerifiedReleaseFacts;
use crate::backend::InstallPhase;
use serde::{Deserialize, Serialize};
use sunrise_launcher_release_verify::{
    check_game_version, is_build, is_game_version, tag_game_line, Channel,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameSlices {
    pub(crate) index: String,
    commit: String,
    slices: BTreeMap<String, String>,
}

/// Checks whether the game release signs both `sdk.json` and `sunrise-release.json` for `triple`.
pub(crate) fn offers_game(
    version: &str,
    source: &str,
    expected_commit: Option<&str>,
    triple: &str,
    base: &Base,
    keys: &[PublicKey],
) -> bool {
    check_game_offer(version, source, expected_commit, triple, base, keys).unwrap_or(false)
}

/// Verifies `sdk.json`, `sunrise-release.json`, game line, commit, and both client slices.
pub(crate) fn check_game_offer(
    version: &str,
    source: &str,
    expected_commit: Option<&str>,
    triple: &str,
    base: &Base,
    keys: &[PublicKey],
) -> Result<bool, Refusal> {
    let channel = Channel::of(source);
    if channel.is_some_and(|channel| !is_build(channel, version))
        || tag_game_line(source) != tag_game_line(version)
    {
        return Ok(false);
    }
    let fetch_error = std::cell::RefCell::new(None);
    let (proof, verified_facts) = crate::backend::installation::prove_release_files_verified(
        source,
        version,
        INDEX,
        true,
        expected_commit,
        keys,
        |name| match base.release_file(source, version, name) {
            Ok(bytes) => Ok(bytes),
            Err(error) => {
                let text = error.to_string();
                let mut slot = fetch_error.borrow_mut();
                if slot.is_none() {
                    *slot = Some(error);
                }
                Err(text)
            }
        },
    )
    .map_err(|why| {
        fetch_error
            .into_inner()
            .unwrap_or_else(|| Refusal::Refused {
                build: version.to_owned(),
                why: why.to_string(),
            })
    })?;
    let refused = |why: String| Refusal::Refused {
        build: version.to_owned(),
        why,
    };
    let Some(facts) = verified_facts else {
        return Err(refused("missing verified release facts".into()));
    };
    let Some(bytes) = base.release_file(source, version, INDEX)? else {
        return Err(Refusal::Host);
    };
    sunrise_launcher_release_verify::check(INDEX, proof.archive(), &sha256(&bytes))
        .map_err(refused)?;
    let commit = game_commit(version, channel, &bytes)?;
    let index = checked_game_index(version, &bytes, &commit)?;
    verify_index_against_facts(version, &index, &facts, expected_commit)?;
    Ok(game_slices(triple)
        .iter()
        .all(|(_, name)| index.asset(name).is_ok()))
}

fn verify_index_against_facts(
    version: &str,
    index: &Index,
    facts: &VerifiedReleaseFacts,
    expected_commit: Option<&str>,
) -> Result<(), Refusal> {
    let refused = |why: String| Refusal::Refused {
        build: version.to_owned(),
        why,
    };
    if facts.build != version {
        return Err(refused(format!(
            "release facts build {:?} does not match {version:?}",
            facts.build
        )));
    }
    if !is_game_version(&index.build.game) {
        return Err(refused(format!(
            "invalid Minecraft version {:?} in {INDEX}",
            index.build.game
        )));
    }
    if let Some(expected_mc) = tag_game_line(version) {
        check_game_version(version, expected_mc, &index.build.game).map_err(refused)?;
    }
    check_game_version(version, &facts.version_id, &index.build.game).map_err(refused)?;
    if index.build.commit != facts.commit {
        return Err(refused(format!(
            "{INDEX} commit {} does not match release commit {}",
            index.build.commit, facts.commit
        )));
    }
    if let Some(expected) = expected_commit {
        if index.build.commit != expected {
            return Err(refused(format!(
                "{INDEX} commit {} does not match target_commitish {expected}",
                index.build.commit
            )));
        }
    }
    Ok(())
}

fn checked_game_index(version: &str, bytes: &[u8], commit: &str) -> Result<Index, Refusal> {
    Index::read(bytes, commit).map_err(|error| Refusal::Refused {
        build: version.to_owned(),
        why: error.to_string(),
    })
}

fn game_slices(triple: &str) -> [(Kind, String); 2] {
    [Kind::Runtime, Kind::Programs].map(|kind| (kind, Asset::name(kind, triple, Side::Client)))
}

/// `game_index` and its digest come from the signed game release, not from the SDK host.
pub(crate) fn stage_game(
    stage: &Path,
    version: &str,
    triple: &str,
    (game_index, digest, facts): (&[u8], &str, &VerifiedReleaseFacts),
    (base, keys): (&Base, &[PublicKey]),
    (stop, progress): (
        Option<&crate::native_mods::Cancellation>,
        &dyn Fn(InstallPhase),
    ),
) -> Result<(PathBuf, GameSlices), Refusal> {
    let refused = |why| Refusal::Refused {
        build: version.to_owned(),
        why,
    };
    if let Some(stop) = stop {
        stop.check().map_err(refused)?;
    }
    let commit = game_commit(version, Channel::of(version), game_index)?;
    if commit != facts.commit {
        return Err(refused(format!(
            "{INDEX} commit {commit} does not match release commit {}",
            facts.commit
        )));
    }
    let index = signed_sdk_index(base, &commit, keys)?;
    let sha256 = sha256(&index);
    sunrise_launcher_release_verify::check(INDEX, digest, &sha256).map_err(refused)?;
    let parsed = checked_game_index(version, &index, &commit)?;
    verify_index_against_facts(version, &parsed, facts, None)?;
    let sdk = Sdk {
        index: parsed,
        sha256,
        dir: stage.to_owned(),
    };
    let mut receipt = GameSlices {
        index: sdk.sha256.clone(),
        commit,
        slices: BTreeMap::new(),
    };
    let wanted = game_slices(triple).map(|(kind, name)| (name, stage.join(kind.name())));
    let mut fetched = Fetched::default();
    for (name, _) in &wanted {
        let asset = sdk.index.asset(name).map_err(|_| Refusal::Host)?;
        fetched.total = fetched.total.saturating_add(asset.size);
        receipt.slices.insert(name.clone(), asset.sha256.clone());
    }
    let report = |phase| match phase {
        SliceProgress::Downloading(bytes) if bytes.total > 0 => progress(
            InstallPhase::Downloading((bytes.done as f32 / bytes.total as f32).min(1.0)),
        ),
        SliceProgress::Downloading(_) => {}
        SliceProgress::Unpacking => progress(InstallPhase::Unpacking),
    };
    for (name, into) in &wanted {
        fetch_into_cancellable(&sdk, base, name, into, &mut fetched, stop, &report)?;
    }
    progress(InstallPhase::Finishing);
    let [(_, runtime), (_, programs)] = wanted;
    let bin = assemble_bin(&runtime, &programs, triple)?;
    if !bin.join(crate::preparer::BINARY).is_file() {
        return Err(refused(
            sdk::Refusal::Missing(vec![crate::preparer::BINARY.into()]).to_string(),
        ));
    }
    Ok((bin, receipt))
}

fn assemble_bin(runtime: &Path, programs: &Path, triple: &str) -> Result<PathBuf, Refusal> {
    let bin = runtime.join("bin");
    let io = |error: std::io::Error| Refusal::Cache(error.to_string());
    // Move libraries beside the executable so ELF $ORIGIN, Mach-O @executable_path, and Windows find them.
    for (folder, libraries_only) in [
        (runtime.join("deps"), true),
        (programs.to_path_buf(), false),
    ] {
        for entry in fs::read_dir(&folder).map_err(io)? {
            let entry = entry.map_err(io)?;
            let name = entry.file_name();
            if libraries_only
                && (!entry.file_type().map_err(io)?.is_file()
                    || !loadable_library(&name.to_string_lossy(), triple))
            {
                continue;
            }
            let to = bin.join(name);
            if to.try_exists().map_err(io)? {
                return Err(io(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    to.display().to_string(),
                )));
            }
            fs::rename(entry.path(), to).map_err(io)?;
        }
    }
    Ok(bin)
}

fn loadable_library(name: &str, triple: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match triple {
        crate::rust_toolchain::WINDOWS_X64_TARGET => name.ends_with(".dll"),
        "aarch64-apple-darwin" => name.ends_with(".dylib"),
        _ => {
            name.ends_with(".so")
                || name.split_once(".so.").is_some_and(|(_, version)| {
                    version
                        .split('.')
                        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_mods::sdk_cache::tests::{index_of, publish};
    use sunrise_launcher_release_verify::{SigningKey, RELEASE_FILE};

    #[test]
    fn nightly_264_distinct_commit_date_authenticates_release_date_and_enforces_game_line() {
        const COMMIT_264: &str = "1a2b3c4000000000000000000000000000000002";
        const SOURCE: &str = "nightly-26.4";
        const VERSION: &str = "nightly-26.4-2026-12-20-1a2b3c4";
        const TRIPLE: &str = "x86_64-unknown-linux-gnu";
        let mirror = tempfile::tempdir().unwrap();
        let base = Base::Folder(mirror.path().to_owned());
        let (key, _) = SigningKey::generate().unwrap();
        let keys = [key.public()];
        let names =
            [Kind::Runtime, Kind::Programs].map(|kind| Asset::name(kind, TRIPLE, Side::Client));
        let slices = [
            (names[0].as_str(), b"runtime".as_slice()),
            (names[1].as_str(), b"programs".as_slice()),
        ];
        // Commit UTC date (2026-12-19) differs from Nightly release UTC date (2026-12-20).
        let mut index = index_of(&slices, "1.99.1");
        index.build.commit = COMMIT_264.into();
        index.build.game = "26.4".into();
        index.build.date = "2026-12-19".into();
        index.build.nightly = Some("nightly-26.4-2026-12-20".into());
        let facts = serde_json::to_vec(&serde_json::json!({
            "contract": 1,
            "channel": "nightly",
            "build": VERSION,
            "commit": COMMIT_264,
            "version_id": "26.4",
            "branch": "nightly/26.4"
        }))
        .unwrap();
        publish(
            mirror.path(),
            SOURCE,
            VERSION,
            &key,
            index.to_json().as_bytes(),
            &[(RELEASE_FILE, facts.as_slice())],
        );

        assert_eq!(
            check_game_offer(VERSION, SOURCE, Some(COMMIT_264), TRIPLE, &base, &keys),
            Ok(true)
        );
        // Substituting sdk.json's commit date (2026-12-19) for the release date is refused.
        assert!(check_game_offer(
            "nightly-26.4-2026-12-19-1a2b3c4",
            SOURCE,
            Some(COMMIT_264),
            TRIPLE,
            &base,
            &keys
        )
        .is_err());
        // Mismatched target_commitish is refused.
        assert!(check_game_offer(
            VERSION,
            SOURCE,
            Some("0c02067000000000000000000000000000000001"),
            TRIPLE,
            &base,
            &keys
        )
        .is_err());

        // Versioned `build_of_in` probes `nightly-26.4` and `nightly-26.4-2026-12-20`.
        let kept = tempfile::tempdir().unwrap();
        assert_eq!(
            build_of_in(kept.path(), VERSION, &base, &keys).unwrap(),
            COMMIT_264
        );

        // Mismatched sdk.json `build.game = "26.3"` is refused by both `check_game_offer` and `build_of_in`.
        let mut wrong_game = index;
        wrong_game.build.game = "26.3".into();
        publish(
            mirror.path(),
            SOURCE,
            VERSION,
            &key,
            wrong_game.to_json().as_bytes(),
            &[(RELEASE_FILE, facts.as_slice())],
        );
        assert!(check_game_offer(VERSION, SOURCE, Some(COMMIT_264), TRIPLE, &base, &keys).is_err());
        let kept_bad = tempfile::tempdir().unwrap();
        assert!(build_of_in(kept_bad.path(), VERSION, &base, &keys).is_err());
    }
}
