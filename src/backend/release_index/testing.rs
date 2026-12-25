//! A scripted index server and a scratch store, for this module's tests and those of what reads the index.
use super::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use sunrise_launcher_release_verify::SigningKey;

pub(crate) const SAMPLE: &str =
    include_str!("../../../crates/release-verify/tests/release-index/release-index.json");
pub(crate) const NOW: u64 = 1_800_000_000;

/// Which index a load gave: the current one, or a stand-in for it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Fresh,
    Saved,
}

/// What the server holds during one attempt.
pub(crate) enum Served {
    Files(Vec<u8>, Vec<u8>),
    NoIndex,
    NoSignature(Vec<u8>),
    Offline,
}

/// A scripted server and a scratch store; any request past the script fails the test.
pub(crate) struct World {
    pub(crate) key: SigningKey,
    pub(crate) dir: tempfile::TempDir,
    script: RefCell<VecDeque<Served>>,
    serving: RefCell<Option<Served>>,
    pub(crate) slept: RefCell<Vec<Duration>>,
    pub(crate) lines: RefCell<Vec<String>>,
    pub(crate) now: Cell<u64>,
}

impl World {
    pub(crate) fn new() -> Self {
        Self {
            key: SigningKey::generate().unwrap().0,
            dir: tempfile::tempdir().unwrap(),
            script: RefCell::default(),
            serving: RefCell::default(),
            slept: RefCell::default(),
            lines: RefCell::default(),
            now: Cell::new(NOW),
        }
    }

    pub(crate) fn signed(&self, json: &str) -> Served {
        let signature = self.key.sign_index(json.as_bytes());
        Served::Files(json.into(), signature.into())
    }

    pub(crate) fn index(&self, serial: u64) -> Served {
        self.signed(&with(|index| index["serial"] = serial.into()))
    }

    pub(crate) fn badly_signed(&self, serial: u64) -> Served {
        match (self.index(serial), self.index(serial + 1)) {
            (Served::Files(json, _), Served::Files(_, signature)) => Served::Files(json, signature),
            _ => unreachable!(),
        }
    }

    pub(crate) fn serve(&self, script: impl IntoIterator<Item = Served>) -> &Self {
        self.script.borrow_mut().extend(script);
        self
    }

    pub(crate) fn run<T>(&self, keys: &[PublicKey], run: impl FnOnce(&Client<'_>) -> T) -> T {
        let fetch = |file: &'static str, limit: usize| {
            if file == index::FILE {
                let next = self.script.borrow_mut().pop_front();
                self.serving
                    .replace(Some(next.expect("an unexpected request")));
            }
            let mut body = match self.serving.borrow().as_ref().unwrap() {
                Served::Files(json, _) | Served::NoSignature(json) if file == index::FILE => {
                    json.clone()
                }
                Served::Files(_, signature) => signature.clone(),
                Served::NoIndex | Served::NoSignature(_) => return Err(Failure::NotFound(file)),
                Served::Offline => return Err(Failure::Network("answered 502".into())),
            };
            body.truncate(limit + 1);
            Ok(body)
        };
        run(&Client {
            store: self.store(),
            keys,
            now: self.now.get(),
            fetch: &fetch,
            sleep: &|wait| self.slept.borrow_mut().push(wait),
            log: &|line| self.lines.borrow_mut().push(line.to_owned()),
        })
    }

    /// [`Self::run`] with this world's key, using up the script.
    pub(crate) fn online<T>(&self, run: impl FnOnce(&Client<'_>) -> T) -> T {
        let answer = self.run(&[self.key.public()], run);
        assert!(self.script.borrow().is_empty(), "a request was not made");
        answer
    }

    pub(crate) fn load(&self, policy: CachePolicy) -> Result<ReleaseIndex, Unusable> {
        self.online(|client| client.load(policy))
    }

    /// The serial loaded, and whether it is the current index's.
    pub(crate) fn loaded(&self, policy: CachePolicy) -> (u64, Origin) {
        match self.load(policy) {
            Ok(index) => (index.serial, Origin::Fresh),
            Err(unusable) => {
                let saved = unusable.saved.expect("a saved copy");
                (saved.index.serial, Origin::Saved)
            }
        }
    }

    pub(super) fn store(&self) -> Store {
        Store::new(self.dir.path().join(FOLDER))
    }

    pub(crate) fn file(&self) -> std::path::PathBuf {
        self.dir.path().join(FOLDER).join("last-good.json")
    }

    pub(crate) fn kept(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.file()).unwrap()).unwrap()
    }

    pub(crate) fn tamper(&self, change: impl FnOnce(&mut Value)) {
        let mut kept = self.kept();
        change(&mut kept);
        std::fs::write(self.file(), kept.to_string()).unwrap();
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.lines.take()
    }

    pub(crate) fn later(&self, seconds: u64) {
        self.now.set(self.now.get() + seconds);
    }
}

/// The sample index, changed, with official launcher mirror entries pointed at `LAUNCHER_REPO`.
pub(crate) fn with(change: impl FnOnce(&mut Value)) -> String {
    let mut index: Value = serde_json::from_str(SAMPLE).unwrap();
    if let Some(releases) = index["launcher"]["releases"].as_array_mut() {
        for release in releases {
            if release["mirror"]["repository"] == "sunrise-org/sunrise-launcher" {
                release["mirror"]["repository"] = crate::backend::LAUNCHER_REPO.into();
            }
        }
    }
    change(&mut index);
    index.to_string()
}

pub(crate) fn sample() -> String {
    with(|_| {})
}
