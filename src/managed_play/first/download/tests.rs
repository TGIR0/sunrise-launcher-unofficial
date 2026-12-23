use super::*;
use crate::{
    backend::Release,
    native_mods::sdk_cache::{
        tests::{index_of, publish},
        Base,
    },
};
use sunrise_launcher_domain::{IndexedBuild, IndexedSdk};
use sunrise_launcher_release_verify::{sha256_hex, SigningKey, RELEASE_FILE, SUMS};

const ROLLING: &str = "nightly-26.4";
const DATED: &str = "nightly-26.4-2026-12-20";
const BUILD: &str = "nightly-26.4-2026-12-20-1a2b3c4";
const NEWER: &str = "nightly-26.4-2026-12-21-1a2b3c4";
const COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
const OTHER: &str = "1a2b3c4000000000000000000000000000009999";

struct Mirror {
    folder: tempfile::TempDir,
    key: SigningKey,
    asset: &'static str,
}

impl Mirror {
    fn new() -> Option<Self> {
        Some(Self {
            folder: tempfile::tempdir().unwrap(),
            key: SigningKey::generate().unwrap().0,
            asset: backend::ASSET?,
        })
    }

    /// Publishes `build` under `source` and returns the digest of its checksum list.
    fn publish(&self, source: &str, build: &str, channel: &str, game: &str) -> String {
        let facts = serde_json::json!({
            "contract": 1, "launcher_min": "1.0.0", "channel": channel,
            "build": build, "commit": COMMIT, "version_id": game
        })
        .to_string();
        let archive = source.as_bytes();
        publish(
            self.folder.path(),
            source,
            build,
            &self.key,
            index_of(&[], "1.0.0").to_json().as_bytes(),
            &[(self.asset, archive), (RELEASE_FILE, facts.as_bytes())],
        );
        sha256_hex(&std::fs::read(self.folder.path().join(source).join(SUMS)).unwrap())
    }

    fn release(&self, source: &str, build: &str, commit: &str, sums: &str) -> Release {
        let nightly = source.starts_with("nightly");
        Release {
            tag: build.into(),
            name: if nightly {
                "Nightly 26.4 2026-12-20 · 1a2b3c4".into()
            } else {
                format!("Sunrise {build}")
            },
            body: String::new(),
            date: String::new(),
            time: String::new(),
            published_at: String::new(),
            asset: Some((crate::signed::asset_url(source, self.asset), 1)),
            prerelease: false,
            nightly: nightly.then(|| source.into()),
            target_commitish: Some(commit.into()),
            indexed: Some(IndexedBuild {
                sums: sums.into(),
                sdk: IndexedSdk::Absent,
            }),
        }
    }

    fn check(
        &self,
        archive: &GameDownload,
        tag: &str,
        pins: &ReleasePins,
    ) -> Result<GameProof, String> {
        let base = Base::Folder(self.folder.path().to_owned());
        let fetch = |name: &str| {
            base.release_file(archive.source(), tag, name)
                .map_err(|error| error.to_string())
        };
        archive
            .prove_pinned(tag, pins, &[self.key.public()], fetch, || None)
            .map_err(String::from)
    }
}

fn pins(commit: &str, sums: &str) -> ReleasePins {
    ReleasePins {
        commit: Some(commit.into()),
        sums: Some(sums.into()),
    }
}

#[test]
fn a_restarted_play_is_held_to_the_published_commit_and_checksums() {
    let Some(mirror) = Mirror::new() else { return };
    let sums = mirror.publish(ROLLING, BUILD, "nightly", "26.4");
    let archive = GameDownload::select(&mirror.release(ROLLING, BUILD, COMMIT, &sums)).unwrap();
    let restart = |published: ReleasePins| {
        let look_up = |source: &str, tag: &str| {
            assert_eq!((source, tag), (ROLLING, BUILD));
            Some(published)
        };
        let check = |archive: &GameDownload, pins: &ReleasePins| mirror.check(archive, BUILD, pins);
        prove(&archive, BUILD, None, look_up, |_, _| None, check)
    };
    let (_, dated) = restart(pins(COMMIT, &sums)).unwrap();
    assert!(dated.is_none());
    assert!(restart(pins(OTHER, &sums)).is_err());
    assert!(restart(pins(COMMIT, &"b".repeat(64))).is_err());

    // A Play that was not restarted keeps what its release said.
    let kept = prove(
        &archive,
        BUILD,
        Some(pins(COMMIT, &sums)),
        |_, _| panic!("looked up known pins"),
        |_, _| None,
        |archive, pins| mirror.check(archive, BUILD, pins),
    );
    assert!(kept.is_ok());
}

#[test]
fn a_moved_rolling_nightly_is_proved_from_its_dated_copy_with_that_copys_checksums() {
    let Some(mirror) = Mirror::new() else { return };
    let rolling = mirror.publish(ROLLING, NEWER, "nightly", "26.4");
    let dated = mirror.publish(DATED, BUILD, "nightly", "26.4");
    assert_ne!(rolling, dated);
    let archive = GameDownload::select(&mirror.release(ROLLING, BUILD, COMMIT, &rolling)).unwrap();
    let recover = |commit: &str, dated_commit: &str, dated_sums: &str| {
        let copy = mirror.release(DATED, BUILD, dated_commit, dated_sums);
        prove(
            &archive,
            BUILD,
            None,
            |_, _| Some(pins(commit, &rolling)),
            |_, _| Some(copy),
            |archive, pins| mirror.check(archive, BUILD, pins),
        )
    };
    // The commit published first wins over the one the dated copy names.
    let (proof, download) = recover(COMMIT, OTHER, &dated).unwrap();
    assert_eq!(download.unwrap().source(), DATED);
    assert_eq!(proof.archive(), sha256_hex(DATED.as_bytes()));
    assert!(recover(OTHER, COMMIT, &dated).is_err());
    assert!(recover(COMMIT, COMMIT, &rolling).is_err());
}

#[test]
fn a_failed_pin_lookup_leaves_the_signed_checks_and_says_so() {
    const STABLE: &str = "26.4-0.88.1";
    let Some(mirror) = Mirror::new() else { return };
    mirror.publish(STABLE, STABLE, "stable", "26.4");
    mirror.publish(ROLLING, BUILD, "nightly", "26.4");
    let unpinned = |source: &str, tag: &str| {
        let release = mirror.release(source, tag, COMMIT, "");
        let archive = GameDownload::select(&release).unwrap();
        let check = |archive: &GameDownload, pins: &ReleasePins| {
            assert_eq!(*pins, ReleasePins::default());
            mirror.check(archive, tag, pins)
        };
        prove(&archive, tag, None, |_, _| None, |_, _| None, check)
    };
    let before = crate::launcher_log::since(0).0;
    assert!(unpinned(STABLE, STABLE).is_ok());
    let (_, lines) = crate::launcher_log::since(before);
    assert!(
        lines
            .iter()
            .any(|line| line.contains(STABLE) && line.contains("only its signed files")),
        "{lines:?}"
    );
    // A Nightly can't be verified without its published commit.
    assert!(unpinned(ROLLING, BUILD).is_err());
    std::fs::write(mirror.folder.path().join(STABLE).join(SUMS), "").unwrap();
    assert!(unpinned(STABLE, STABLE).is_err());
}
