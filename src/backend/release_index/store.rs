//! The last good release index and the highest serial accepted, in one file that is replaced
//! whole and only under a lock, so launchers running at the same time can't lower the serial.
use super::Reason;
use std::{fs, io, path::PathBuf};

const FILE: &str = "last-good.json";
const LOCK: &str = ".last-good.lock";

#[derive(Debug)]
pub(super) enum StoreError {
    Io(io::Error),
    /// The file isn't what this launcher writes.
    Damaged,
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Kept {
    /// The highest serial ever accepted. It outlives the copy and never goes down.
    pub(super) serial: Option<u64>,
    /// When the copy was last confirmed as the current index (Unix seconds).
    pub(super) checked: u64,
    /// When the network was last asked (Unix seconds).
    pub(super) attempted: u64,
    /// Why that attempt failed; None when it succeeded.
    pub(super) failure: Option<Reason>,
    /// The index exactly as signed, or empty when no copy is kept.
    pub(super) json: String,
    pub(super) signature: String,
}

/// What a damaged file can still say: a lost copy is fetched again, a lost serial is not.
#[derive(serde::Deserialize)]
struct Floor {
    serial: Option<u64>,
}

pub(super) struct Store {
    dir: PathBuf,
}

impl Store {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// What is kept (nothing yet: the default), and whether the file was damaged.
    pub(super) fn read(&self) -> io::Result<(Kept, bool)> {
        if !self.dir.join(FILE).try_exists()? {
            return Ok((Kept::default(), false));
        }
        let _gate = self.lock()?;
        self.read_locked()
    }

    /// Keeps a newly verified index, unless a newer one was accepted meanwhile: that one's serial.
    pub(super) fn accept(
        &self,
        serial: u64,
        json: &str,
        signature: &str,
        now: u64,
    ) -> io::Result<Option<u64>> {
        let mut newer = None;
        self.update(|kept| {
            newer = kept.serial.filter(|accepted| *accepted > serial);
            if newer.is_none() {
                *kept = Kept {
                    serial: Some(serial),
                    checked: now,
                    attempted: now,
                    failure: None,
                    json: json.to_owned(),
                    signature: signature.to_owned(),
                };
            }
        })?;
        Ok(newer)
    }

    /// Notes a failed attempt, and gives what is kept.
    pub(super) fn fail(&self, reason: Reason, now: u64) -> io::Result<Kept> {
        self.update(|kept| {
            kept.attempted = now;
            kept.failure = Some(reason);
        })
    }

    /// Forgets the copy if it is still `json`; its serial stays.
    pub(super) fn drop_copy(&self, json: &str) -> io::Result<()> {
        self.update(|kept| {
            if kept.json == json {
                kept.json.clear();
                kept.signature.clear();
            }
        })
        .map(drop)
    }

    fn update(&self, change: impl FnOnce(&mut Kept)) -> io::Result<Kept> {
        fs::create_dir_all(&self.dir)?;
        let _gate = self.lock()?;
        let (before, _) = self.read_locked()?;
        let mut kept = before.clone();
        change(&mut kept);
        if kept != before {
            self.write_locked(&kept)?;
        }
        Ok(kept)
    }

    /// Held until the file is dropped.
    fn lock(&self) -> io::Result<fs::File> {
        let gate = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join(LOCK))?;
        gate.lock()?;
        Ok(gate)
    }

    fn read_locked(&self) -> io::Result<(Kept, bool)> {
        let bytes = match fs::read(self.dir.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((Kept::default(), false));
            }
            Err(error) => return Err(error),
        };
        Ok(match serde_json::from_slice(&bytes) {
            Ok(kept) => (kept, false),
            Err(_) => {
                let serial = serde_json::from_slice::<Floor>(&bytes)
                    .ok()
                    .and_then(|floor| floor.serial);
                let kept = Kept {
                    serial,
                    ..Kept::default()
                };
                (kept, true)
            }
        })
    }

    fn write_locked(&self, kept: &Kept) -> io::Result<()> {
        let mut temp = tempfile::Builder::new()
            .prefix(".last-good-")
            .tempfile_in(&self.dir)?;
        io::Write::write_all(&mut temp, &serde_json::to_vec(kept)?)?;
        temp.as_file().sync_all()?;
        temp.persist(self.dir.join(FILE))?;
        #[cfg(unix)]
        fs::File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
}
