//! A Stable's commit comes from its signed `sunrise-release.json`; GitHub may name only a branch.
use super::*;
use crate::native_mods::sdk_cache::tests::{index_of, publish};
use sunrise_launcher_domain::{IndexedBuild, IndexedSdk};
use sunrise_launcher_release_verify::{sha256_hex, SigningKey};

const STABLE: &str = "26.4-0.1.0";
const NIGHTLY_264: &str = "nightly-26.4-2026-12-20-1a2b3c4";
const DEV_264: &str = "dev-26.4-2026-12-20-1a2b3c4";
const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
const OTHER: &str = "1a2b3c4000000000000000000000000000009999";

fn release(source: &str, tag: &str, file: &str, target: Option<&str>) -> Release {
    let title = match Channel::of(source) {
        Some(Channel::Nightly) => "Nightly 26.4 2026-12-20 · 1a2b3c4",
        Some(Channel::Dev) => "Dev 26.4 2026-12-20 · 1a2b3c4",
        None => "Sunrise 26.4-0.1.0",
    };
    Release {
        tag: tag.into(),
        name: title.into(),
        body: String::new(),
        date: "2026-12-20".into(),
        time: String::new(),
        published_at: String::new(),
        asset: Some((crate::signed::asset_url(source, file), 1)),
        prerelease: false,
        nightly: Channel::of(source).map(|_| source.into()),
        target_commitish: target.map(str::to_owned),
        indexed: None,
    }
}

/// A mirror holding `tag` published under `source`, whose signed facts are the right ones changed by `edit`.
struct Published {
    mirror: tempfile::TempDir,
    key: SigningKey,
    source: &'static str,
    tag: &'static str,
}

impl Published {
    fn new(
        source: &'static str,
        tag: &'static str,
        channel: &str,
        edit: impl FnOnce(&mut serde_json::Value),
    ) -> Self {
        let mirror = tempfile::tempdir().unwrap();
        let (key, _) = SigningKey::generate().unwrap();
        let mut facts = serde_json::json!({
            "contract": 1, "launcher_min": "1.0.0", "channel": channel,
            "build": tag, "commit": COMMIT, "version_id": "26.4"
        });
        edit(&mut facts);
        let facts = facts.to_string();
        let mut index = index_of(&[], "1.0.0");
        index.build.commit = COMMIT.into();
        index.build.game = "26.4".into();
        let mut files: Vec<(&str, &[u8])> = vec![(RELEASE_FILE, facts.as_bytes())];
        files.extend(ASSET.map(|asset| (asset, b"archive".as_slice())));
        let index = index.to_json();
        publish(mirror.path(), source, tag, &key, index.as_bytes(), &files);
        Self {
            mirror,
            key,
            source,
            tag,
        }
    }

    fn prove(
        &self,
        file: &str,
        pins: &ReleasePins,
        refresh: impl FnOnce() -> Option<String>,
    ) -> Result<GameProof, ProveError> {
        let base = Base::Folder(self.mirror.path().to_owned());
        let download = GameDownload {
            source: self.source.into(),
            file: file.into(),
            size: 1,
            requested: None,
            time: String::new(),
            published_at: String::new(),
        };
        let fetch = |name: &str| {
            base.release_file(self.source, self.tag, name)
                .map_err(|error| error.to_string())
        };
        download.prove_pinned(self.tag, pins, &[self.key.public()], fetch, refresh)
    }
}

fn files() -> impl Iterator<Item = &'static str> {
    let sdk = sdk_target(selected_game_architecture(&Settings::default())).map(|_| INDEX);
    ASSET.into_iter().chain(sdk)
}

#[test]
fn a_stable_published_from_a_branch_is_selected_and_proved_by_its_signed_facts() {
    let published = Published::new(STABLE, STABLE, "stable", |_| {});
    for file in files() {
        for target in [Some("main"), Some("release/26.4"), None, Some(COMMIT)] {
            let release = release(STABLE, STABLE, file, target);
            let download = GameDownload::select(&release).unwrap();
            assert_eq!(download.file, file);
            let pins = ReleasePins::of(&release);
            assert_eq!(pins.commit.as_deref(), target.filter(|t| *t == COMMIT));
            let proof = published.prove(file, &pins, || None).unwrap();
            assert!(proof.facts.is_some(), "{file} {target:?}");
        }
        // A full commit GitHub does name must still be the signed one.
        let pins = ReleasePins::of(&release(STABLE, STABLE, file, Some(OTHER)));
        assert!(published.prove(file, &pins, || None).is_err(), "{file}");
    }
}

#[test]
fn a_stable_without_a_published_commit_still_needs_its_own_signed_facts() {
    let refused = |edit: fn(&mut serde_json::Value)| {
        let published = Published::new(STABLE, STABLE, "stable", edit);
        for file in files() {
            let proof = published.prove(file, &ReleasePins::default(), || None);
            assert!(proof.is_err(), "{file}");
        }
    };
    refused(|facts| facts["build"] = "26.4-0.1.1".into());
    refused(|facts| facts["channel"] = "nightly".into());
    refused(|facts| facts["version_id"] = "26.3".into());
    refused(|facts| facts["commit"] = "main".into());
    refused(|facts| facts["branch"] = "release/26.3".into());
}

#[test]
fn a_nightly_or_dev_build_still_needs_its_full_published_commit() {
    for (source, tag, channel) in [
        ("nightly-26.4", NIGHTLY_264, "nightly"),
        ("nightly-26.4-2026-12-20", NIGHTLY_264, "nightly"),
        (DEV_264, DEV_264, "dev"),
    ] {
        let published = Published::new(source, tag, channel, |_| {});
        for file in files() {
            for target in [Some("main"), Some("1a2b3c4"), Some(OTHER), None] {
                let release = release(source, tag, file, target);
                // Only the signed facts can tell another commit with the same prefix.
                let selected = GameDownload::select(&release).is_ok();
                assert_eq!(selected, target == Some(OTHER), "{source} {target:?}");
                let proof = published.prove(file, &ReleasePins::of(&release), || None);
                assert!(proof.is_err(), "{source} {file} {target:?}");
            }
            let pins = ReleasePins::of(&release(source, tag, file, Some(COMMIT)));
            assert!(published.prove(file, &pins, || None).is_ok(), "{source}");
        }
    }
}

#[test]
fn a_download_must_come_with_the_checksum_list_the_index_names() {
    let published = Published::new(STABLE, STABLE, "stable", |_| {});
    let sums = fs::read(published.mirror.path().join(STABLE).join(SUMS)).unwrap();
    let sums = sha256_hex(&sums);
    for file in files() {
        let mut release = release(STABLE, STABLE, file, Some("main"));
        let mut prove = |pinned: &str, current: Option<&str>| {
            release.indexed = Some(IndexedBuild {
                sums: pinned.into(),
                sdk: IndexedSdk::Absent,
            });
            let current = current.map(str::to_owned);
            published.prove(file, &ReleasePins::of(&release), || current)
        };
        let old = "b".repeat(64);
        assert!(prove(&sums, None).is_ok());
        assert!(prove(&old, Some(&sums)).is_ok());
        assert!(prove(&old, Some(&old)).is_err());
        assert!(prove(&old, None).is_err());
    }
}
