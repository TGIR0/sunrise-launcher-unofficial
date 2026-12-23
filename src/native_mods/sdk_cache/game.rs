//! Install the two signed SDK slices that make up a playable game without a Rust toolchain.
use super::*;
use crate::backend::installation::{self, VerifiedReleaseFacts};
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
    let expected_commit = installation::release_commit(source, expected_commit);
    let fetch_error = std::cell::RefCell::new(None);
    let proved = installation::prove_release_files_verified(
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
    let Some(facts) = proved.facts else {
        return Err(refused("missing verified release facts".into()));
    };
    let Some(bytes) = base.release_file(source, version, INDEX)? else {
        return Err(Refusal::Host);
    };
    sunrise_launcher_release_verify::check(INDEX, proved.proof.archive(), &sha256(&bytes))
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
            "launcher_min": "1.0.0",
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

    #[test]
    fn a_stable_published_from_a_branch_is_offered_and_cached_by_its_signed_commit() {
        const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
        const OTHER: &str = "1a2b3c4000000000000000000000000000009999";
        const STABLE: &str = "26.4-0.1.0";
        const TRIPLE: &str = "x86_64-unknown-linux-gnu";
        let mirror = tempfile::tempdir().unwrap();
        let base = Base::Folder(mirror.path().to_owned());
        let (key, _) = SigningKey::generate().unwrap();
        let keys = [key.public()];
        let names = game_slices(TRIPLE).map(|(_, name)| name);
        let slices = [
            (names[0].as_str(), b"runtime".as_slice()),
            (names[1].as_str(), b"programs".as_slice()),
        ];
        let mut index = index_of(&slices, "1.99.1");
        index.build.commit = COMMIT.into();
        index.build.game = "26.4".into();
        let index = index.to_json();
        let publish_facts = |build: &str, channel: &str, commit: &str| {
            let facts = serde_json::json!({
                "contract": 1, "launcher_min": "1.0.0", "channel": channel, "build": build,
                "commit": commit, "version_id": "26.4", "branch": "release/26.4"
            })
            .to_string();
            let files = [(RELEASE_FILE, facts.as_bytes())];
            publish(
                mirror.path(),
                STABLE,
                STABLE,
                &key,
                index.as_bytes(),
                &files,
            );
        };
        let offer = |target| check_game_offer(STABLE, STABLE, target, TRIPLE, &base, &keys);
        let cached =
            |kept: &Path, target| build_of_in_with_commit(kept, STABLE, target, &base, &keys);

        publish_facts(STABLE, "stable", COMMIT);
        for target in [Some("main"), None, Some(COMMIT)] {
            assert_eq!(offer(target), Ok(true), "{target:?}");
            let kept = tempfile::tempdir().unwrap();
            assert_eq!(cached(kept.path(), target).unwrap(), COMMIT, "{target:?}");
            let read = kept_build_of_in(kept.path(), STABLE, &base);
            assert_eq!(read.as_deref(), Some(COMMIT), "{target:?}");
            // The kept build answers under every form of the target, but not for another commit.
            assert_eq!(cached(kept.path(), Some("main")).unwrap(), COMMIT);
            assert!(cached(kept.path(), Some(OTHER)).is_err());
        }
        assert!(offer(Some(OTHER)).is_err());
        assert!(cached(tempfile::tempdir().unwrap().path(), Some(OTHER)).is_err());

        for (build, channel, commit) in [
            ("26.4-0.1.1", "stable", COMMIT),
            (STABLE, "nightly", COMMIT),
            (STABLE, "stable", OTHER),
        ] {
            publish_facts(build, channel, commit);
            let kept = tempfile::tempdir().unwrap();
            assert!(offer(Some("main")).is_err(), "{build} {channel} {commit}");
            assert!(cached(kept.path(), Some("main")).is_err());
            assert!(kept_build_of_in(kept.path(), STABLE, &base).is_none());
        }
    }

    #[test]
    fn only_a_stable_may_lack_a_published_commit_on_github() {
        const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
        const STABLE: &str = "26.4-0.1.0";
        const NIGHTLY: &str = "nightly-26.4-2026-12-20-1a2b3c4";
        const DEV: &str = "dev-26.4-2026-12-20-1a2b3c4";
        let github = Base::Url(DEFAULT_BASE.into());
        let resolve = |tag, version, target, published: Option<&str>| {
            let published = published.map(str::to_owned);
            resolve_expected_commit(&github, tag, version, true, target, || published)
        };
        for target in [Some("main"), None] {
            assert_eq!(resolve(STABLE, STABLE, target, None), Ok(None));
            let found = resolve(STABLE, STABLE, target, Some(COMMIT));
            assert_eq!(found, Ok(Some(COMMIT.to_owned())), "{target:?}");
            for (tag, version) in [("nightly-26.4", NIGHTLY), (DEV, DEV)] {
                assert!(resolve(tag, version, target, None).is_err(), "{tag}");
                assert!(
                    resolve(tag, version, target, Some("main")).is_err(),
                    "{tag}"
                );
            }
        }
    }

    #[test]
    fn signed_game_index_enforces_required_release_facts_and_index_for_line_checks_game_line() {
        const COMMIT_264: &str = "1a2b3c4000000000000000000000000000000002";
        const COMMIT_ALT: &str = "1a2b3c4000000000000000000000000000009999";
        const NIGHTLY_TAG: &str = "nightly-26.4-2026-12-20";
        const NIGHTLY_VER: &str = "nightly-26.4-2026-12-20-1a2b3c4";
        const STABLE_264: &str = "26.4-0.1.0";
        let mirror = tempfile::tempdir().unwrap();
        let base = Base::Folder(mirror.path().to_owned());
        let (key, _) = SigningKey::generate().unwrap();
        let keys = [key.public()];
        let mut index = index_of(&[], crate::rust_toolchain::VERSION);
        index.build.commit = COMMIT_264.into();
        index.build.game = "26.4".into();
        index.build.date = "2026-12-19".into();

        // Missing sunrise-release.json is rejected for versioned Nightly and non-26.3 Stable.
        publish(
            mirror.path(),
            NIGHTLY_TAG,
            NIGHTLY_VER,
            &key,
            index.to_json().as_bytes(),
            &[],
        );
        publish(
            mirror.path(),
            STABLE_264,
            STABLE_264,
            &key,
            index.to_json().as_bytes(),
            &[],
        );
        assert!(build_of_in(
            tempfile::tempdir().unwrap().path(),
            NIGHTLY_VER,
            &base,
            &keys
        )
        .is_err());
        assert!(build_of_in(
            tempfile::tempdir().unwrap().path(),
            STABLE_264,
            &base,
            &keys
        )
        .is_err());

        // Mismatched commit in sunrise-release.json (even with same 7-char prefix) is rejected.
        let bad_commit_facts = serde_json::to_vec(&serde_json::json!({
            "contract": 1,
            "launcher_min": "1.0.0",
            "channel": "nightly",
            "build": NIGHTLY_VER,
            "commit": COMMIT_ALT,
            "version_id": "26.4",
            "branch": "nightly/26.4"
        }))
        .unwrap();
        publish(
            mirror.path(),
            NIGHTLY_TAG,
            NIGHTLY_VER,
            &key,
            index.to_json().as_bytes(),
            &[(RELEASE_FILE, bad_commit_facts.as_slice())],
        );
        assert!(build_of_in(
            tempfile::tempdir().unwrap().path(),
            NIGHTLY_VER,
            &base,
            &keys
        )
        .is_err());

        // Valid dated-only S3 release facts succeed for build_of_in (commit date != release date).
        let good_facts = serde_json::to_vec(&serde_json::json!({
            "contract": 1,
            "launcher_min": "1.0.0",
            "channel": "nightly",
            "build": NIGHTLY_VER,
            "commit": COMMIT_264,
            "version_id": "26.4",
            "branch": "nightly/26.4"
        }))
        .unwrap();
        publish(
            mirror.path(),
            NIGHTLY_TAG,
            NIGHTLY_VER,
            &key,
            index.to_json().as_bytes(),
            &[(RELEASE_FILE, good_facts.as_slice())],
        );
        assert_eq!(
            build_of_in(
                tempfile::tempdir().unwrap().path(),
                NIGHTLY_VER,
                &base,
                &keys
            )
            .unwrap(),
            COMMIT_264
        );

        // Downstream SDK-by-commit lookup enforces expected game line.
        let sdk_tag = format!("sdk-{COMMIT_264}");
        publish(
            mirror.path(),
            &sdk_tag,
            &sdk_tag,
            &key,
            index.to_json().as_bytes(),
            &[],
        );
        let sdk_root = tempfile::tempdir().unwrap();
        assert!(
            index_in_for_line(sdk_root.path(), &base, COMMIT_264, Some("26.3"), &keys).is_err()
        );
        let sdk =
            index_in_for_line(sdk_root.path(), &base, COMMIT_264, Some("26.4"), &keys).unwrap();
        assert_eq!(sdk.index.build.game, "26.4");

        // Explicit expected_commit is enforced on required S3 releases.
        assert!(signed_game_index_with_commit(
            &base,
            NIGHTLY_TAG,
            NIGHTLY_VER,
            Some(Channel::Nightly),
            Some(COMMIT_ALT),
            &keys
        )
        .is_err());
        assert!(signed_game_index_with_commit(
            &base,
            NIGHTLY_TAG,
            NIGHTLY_VER,
            Some(Channel::Nightly),
            Some("1a2b3c4"),
            &keys
        )
        .is_err());
        assert_eq!(
            build_of_in_with_commit(
                tempfile::tempdir().unwrap().path(),
                NIGHTLY_VER,
                Some(COMMIT_264),
                &base,
                &keys
            )
            .unwrap(),
            COMMIT_264
        );

        // Unpinned mirror lookup never writes an unauthenticated mapping into versions/<version>.
        let unpinned_versions = tempfile::tempdir().unwrap();
        assert_eq!(
            build_of_in(unpinned_versions.path(), NIGHTLY_VER, &base, &keys).unwrap(),
            COMMIT_264
        );
        assert!(!unpinned_versions.path().join(NIGHTLY_VER).exists());

        // Bare SHA in versions/<version> cannot bypass expected_commit on an S3 release.
        let mut wrong_sdk = index.clone();
        wrong_sdk.build.commit = COMMIT_ALT.into();
        wrong_sdk.build.game = "26.3".into();
        let wrong_sdk_tag = format!("sdk-{COMMIT_ALT}");
        publish(
            mirror.path(),
            &wrong_sdk_tag,
            &wrong_sdk_tag,
            &key,
            wrong_sdk.to_json().as_bytes(),
            &[],
        );
        let cache_root = tempfile::tempdir().unwrap();
        let versions = cache_root.path().join("versions");
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join(STABLE_264), COMMIT_ALT).unwrap();
        assert!(build_of_in(&versions, STABLE_264, &base, &keys).is_err());
        fs::write(versions.join(STABLE_264), COMMIT_264).unwrap();
        assert!(build_of_in(&versions, STABLE_264, &base, &keys).is_err());
        assert!(kept_build_of_in(&versions, STABLE_264, &base).is_none());

        // Pinned mirror writes authenticated metadata bound to its base and verified commit.
        let pinned_root = tempfile::tempdir().unwrap();
        let pinned_versions = pinned_root.path().join("versions");
        assert_eq!(
            build_of_in_with_commit(
                &pinned_versions,
                NIGHTLY_VER,
                Some(COMMIT_264),
                &base,
                &keys
            )
            .unwrap(),
            COMMIT_264
        );
        assert_eq!(
            kept_build_of_in(&pinned_versions, NIGHTLY_VER, &base).as_deref(),
            Some(COMMIT_264)
        );
        let github_base = Base::Url(DEFAULT_BASE.into());
        assert!(kept_build_of_in(&pinned_versions, NIGHTLY_VER, &github_base).is_none());
        assert!(build_of_in_with_commit(
            &pinned_versions,
            NIGHTLY_VER,
            Some(COMMIT_ALT),
            &base,
            &keys
        )
        .is_err());

        // Mirror-written bare SHA cannot satisfy live GitHub lookup for an S3 build.
        let gh_versions = tempfile::tempdir().unwrap();
        fs::write(gh_versions.path().join(NIGHTLY_VER), COMMIT_264).unwrap();
        assert!(kept_build_of_in(gh_versions.path(), NIGHTLY_VER, &github_base).is_none());
        assert!(cached_build_of(
            gh_versions.path(),
            NIGHTLY_VER,
            Some(COMMIT_264),
            &github_base,
            &keys
        )
        .unwrap()
        .is_none());
    }
}
