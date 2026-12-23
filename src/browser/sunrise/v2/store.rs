use super::fetch::{self, FetchError};
use super::{Catalog, LoadError, COMMIT_LOCK};
use crate::i18n::{tr, trf};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use sunrise_launcher_smod::index_v2::{self, Index, VerifyError};

const CACHE_INDEX: &str = "index.json";
const CACHE_SIG: &str = "index.json.minisig";
const PUBLISH_LOCK_FILE: &str = ".registry-publish.lock";
pub(super) const STATE_FILE: &str = "state.json";

/// Cross-process publication gate (`COMMIT_LOCK` followed by `<mod-browser>/.registry-publish.lock`).
pub(super) struct PublishGuard {
    _process: MutexGuard<'static, ()>,
    _file: fs::File,
}

impl PublishGuard {
    pub(super) fn acquire(cache_dir: &Path) -> Result<Self, LoadError> {
        let process = COMMIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let lock_dir = lock_dir_for(cache_dir);
        let dir_new = !lock_dir.exists();
        fs::create_dir_all(lock_dir)
            .map_err(|e| LoadError::Fetch(format!("{}: {e}", lock_dir.display())))?;
        if dir_new {
            sync_dir_load(lock_dir)?;
            if let Some(parent) = lock_dir.parent().filter(|p| !p.as_os_str().is_empty()) {
                sync_dir_load(parent)?;
            }
        }
        let lock_path = lock_dir.join(PUBLISH_LOCK_FILE);
        let file = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| LoadError::Fetch(format!("{}: {e}", lock_path.display())))?;
        file.lock()
            .map_err(|e| LoadError::Fetch(format!("{}: {e}", lock_path.display())))?;
        Ok(Self {
            _process: process,
            _file: file,
        })
    }

    pub(super) fn acquire_if_present(cache_dir: &Path) -> Result<Option<Self>, LoadError> {
        if !lock_dir_for(cache_dir).exists() {
            return Ok(None);
        }
        Self::acquire(cache_dir).map(Some)
    }
}

fn lock_dir_for(cache_dir: &Path) -> &Path {
    cache_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn sync_dir_load(dir: &Path) -> Result<(), LoadError> {
    crate::profile_txn::durable::sync_dir(dir)
        .map_err(|e| LoadError::Fetch(format!("{}: {e}", dir.display())))
}

fn ensure_durable_dir(dir: &Path) -> Result<(), LoadError> {
    let dir_new = !dir.exists();
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty());
    let parent_new = parent.is_some_and(|p| !p.exists());
    fs::create_dir_all(dir).map_err(|e| LoadError::Fetch(format!("{}: {e}", dir.display())))?;
    if dir_new {
        sync_dir_load(dir)?;
        if let Some(parent) = parent {
            sync_dir_load(parent)?;
            if let Some(grandparent) = parent
                .parent()
                .filter(|p| parent_new && !p.as_os_str().is_empty())
            {
                sync_dir_load(grandparent)?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub(super) struct PersistedState {
    pub(super) highest_serial: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) active: Option<ActiveCache>,
}

/// `state.json` as written: the serial floor must parse, while the snapshot pointer is a cache.
#[derive(Deserialize)]
struct StoredState {
    highest_serial: u64,
    #[serde(default)]
    active: Option<serde_json::Value>,
}

/// The committed snapshot by ID (`snapshot-<serial>-<16 hex digits>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ActiveCache {
    snapshot: String,
}

impl ActiveCache {
    fn index_name(&self) -> String {
        format!("{}.json", self.snapshot)
    }

    fn signature_name(&self) -> String {
        format!("{}.json.minisig", self.snapshot)
    }
}

fn valid_snapshot_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("snapshot-") else {
        return false;
    };
    let Some((serial, nonce)) = rest.split_once('-') else {
        return false;
    };
    !serial.is_empty()
        && serial.bytes().all(|b| b.is_ascii_digit())
        && nonce.len() == 16
        && nonce
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PublishStep {
    Index,
    Signature,
    State,
}

/// Self-contained registry catalogue verifier, cache, and rollback-state store.
pub struct Store {
    cache_dir: PathBuf,
    keys: Vec<String>,
    highest_serial: Option<u64>,
    schema: u32,
    seed_v2_cache_dir: Option<PathBuf>,
}

impl Store {
    /// Creates a schema-2 store rooted at `cache_dir` trusting `keys`.
    pub fn new(cache_dir: PathBuf, keys: &[&str]) -> Self {
        Self::with_highest_serial(cache_dir, keys, None)
    }

    /// Creates a schema-3 store rooted at `cache_dir` trusting `keys`.
    pub fn new_v3(cache_dir: PathBuf, keys: &[&str]) -> Self {
        Self::with_highest_serial_v3(cache_dir, keys, None)
    }

    /// Creates a schema-2 store seeded with an in-memory `highest_serial` floor.
    pub fn with_highest_serial(
        cache_dir: PathBuf,
        keys: &[&str],
        highest_serial: Option<u64>,
    ) -> Self {
        Self {
            cache_dir,
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            highest_serial,
            schema: index_v2::SCHEMA,
            seed_v2_cache_dir: None,
        }
    }

    /// Creates a schema-3 store seeded with an in-memory `highest_serial` floor.
    pub fn with_highest_serial_v3(
        cache_dir: PathBuf,
        keys: &[&str],
        highest_serial: Option<u64>,
    ) -> Self {
        Self {
            cache_dir,
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            highest_serial,
            schema: index_v2::SCHEMA_V3,
            seed_v2_cache_dir: None,
        }
    }

    /// Seeds pre-latch v3 rollback protection from `v2_cache_dir/state.json` when v3 has no state yet.
    pub(crate) fn with_v2_floor_dir(mut self, v2_cache_dir: PathBuf) -> Self {
        self.seed_v2_cache_dir = Some(v2_cache_dir);
        self
    }

    /// Returns the highest accepted serial tracked in memory or on disk.
    pub fn highest_serial(&self) -> Result<Option<u64>, LoadError> {
        let disk_serial = match PublishGuard::acquire_if_present(&self.cache_dir)? {
            Some(publish) => {
                read_state_locked(&self.cache_dir, &publish)?.map(|state| state.highest_serial)
            }
            None => None,
        };
        Ok(combine_serial(self.highest_serial, disk_serial))
    }

    /// Fetches `index.signed` from `source`, verifies signature and serial, and caches it.
    pub fn fetch_and_load(&mut self, source: &str, now_unix: i64) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        let fetched = fetch::fetch_raw(source);
        self.load_from_fetch_result(fetched, now_unix)
    }

    /// Applies a structured fetch result against this store's keys, rollback state, and cache.
    pub(crate) fn load_from_fetch_result(
        &mut self,
        fetched: Result<(Vec<u8>, Vec<u8>), FetchError>,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        match fetched {
            Ok((bytes, sig_bytes)) => self.accept_raw_bytes(&bytes, &sig_bytes, now_unix),
            Err(FetchError::MissingSignature(reason)) => Err(LoadError::BadSignature(reason)),
            Err(error @ (FetchError::NotFound(_) | FetchError::Other(_))) => {
                let publish = PublishGuard::acquire(&self.cache_dir)?;
                self.load_fetch_error_locked(&publish, error, now_unix)
            }
        }
    }

    /// Applies a structured fetch result while the caller holds [`PublishGuard`].
    pub(super) fn load_from_fetch_result_locked(
        &mut self,
        publish: &PublishGuard,
        fetched: Result<(Vec<u8>, Vec<u8>), FetchError>,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        match fetched {
            Ok((bytes, sig_bytes)) => {
                let signature = std::str::from_utf8(&sig_bytes).map_err(|e| {
                    LoadError::BadSignature(format!("invalid UTF-8 signature: {e}"))
                })?;
                let index = self.verify_payload(&bytes, signature)?;
                self.commit_verified_locked(
                    publish,
                    index,
                    &bytes,
                    signature,
                    now_unix,
                    |_, path, data| fetch::write_atomic(path, data).map_err(LoadError::Fetch),
                )
            }
            Err(FetchError::MissingSignature(reason)) => Err(LoadError::BadSignature(reason)),
            Err(error @ (FetchError::NotFound(_) | FetchError::Other(_))) => {
                self.load_fetch_error_locked(publish, error, now_unix)
            }
        }
    }

    fn load_fetch_error_locked(
        &mut self,
        publish: &PublishGuard,
        error: FetchError,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        if self.schema == index_v2::SCHEMA_V3 {
            read_state_locked(&self.cache_dir, publish)?;
            return Err(LoadError::Fetch(error.into_message()));
        }
        match self.load_cached_locked(publish, now_unix) {
            Ok(catalog) => Ok(catalog),
            Err(
                err @ (LoadError::KeyNotConfigured
                | LoadError::Rollback { .. }
                | LoadError::CorruptState(_)),
            ) => Err(err),
            Err(_) => Err(LoadError::Fetch(error.into_message())),
        }
    }

    /// Applies a completed fetch result against this store's keys, rollback state, and cache.
    pub fn load_from_fetch(
        &mut self,
        fetched: Result<(Vec<u8>, Vec<u8>), String>,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.load_from_fetch_result(fetched.map_err(FetchError::Other), now_unix)
    }

    /// Verifies exact `bytes` and raw `signature_bytes`, enforces monotonic `serial`, and caches.
    pub fn accept_raw_bytes(
        &mut self,
        bytes: &[u8],
        signature_bytes: &[u8],
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        let signature = std::str::from_utf8(signature_bytes)
            .map_err(|e| LoadError::BadSignature(format!("invalid UTF-8 signature: {e}")))?;
        self.accept_bytes(bytes, signature, now_unix)
    }

    /// Verifies exact `bytes` and `signature`, enforces monotonic `serial`, and publishes to cache.
    pub fn accept_bytes(
        &mut self,
        bytes: &[u8],
        signature: &str,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.accept_bytes_inner(bytes, signature, now_unix, |_, path, data| {
            fetch::write_atomic(path, data).map_err(LoadError::Fetch)
        })
    }

    #[cfg(test)]
    pub(super) fn accept_bytes_with_writer<W>(
        &mut self,
        bytes: &[u8],
        signature: &str,
        now_unix: i64,
        mut write_file: W,
    ) -> Result<Catalog, LoadError>
    where
        W: FnMut(PublishStep, &Path, &[u8]) -> Result<(), String>,
    {
        self.accept_bytes_inner(bytes, signature, now_unix, |step, path, data| {
            write_file(step, path, data).map_err(LoadError::Fetch)
        })
    }

    fn verify_payload(&self, bytes: &[u8], signature: &str) -> Result<Index, VerifyError> {
        let key_refs: Vec<&str> = self.keys.iter().map(String::as_str).collect();
        if self.schema == index_v2::SCHEMA_V3 {
            index_v2::verify_and_parse_v3(bytes, signature, &key_refs)
        } else {
            index_v2::verify_and_parse(bytes, signature, &key_refs)
        }
    }

    fn accept_bytes_inner<W>(
        &mut self,
        bytes: &[u8],
        signature: &str,
        now_unix: i64,
        write_file: W,
    ) -> Result<Catalog, LoadError>
    where
        W: FnMut(PublishStep, &Path, &[u8]) -> Result<(), LoadError>,
    {
        self.require_keys()?;
        let index = self.verify_payload(bytes, signature)?;
        let publish = PublishGuard::acquire(&self.cache_dir)?;
        self.commit_verified_locked(&publish, index, bytes, signature, now_unix, write_file)
    }

    fn commit_verified_locked<W>(
        &mut self,
        publish: &PublishGuard,
        index: Index,
        bytes: &[u8],
        signature: &str,
        now_unix: i64,
        write_file: W,
    ) -> Result<Catalog, LoadError>
    where
        W: FnMut(PublishStep, &Path, &[u8]) -> Result<(), LoadError>,
    {
        let state = read_state_locked(&self.cache_dir, publish)?;
        let disk_serial = match &state {
            Some(existing) => Some(existing.highest_serial),
            None => match &self.seed_v2_cache_dir {
                Some(v2_dir) => read_state_locked(v2_dir, publish)?.map(|s| s.highest_serial),
                None => None,
            },
        };
        let highest = combine_serial(self.highest_serial, disk_serial);
        if let Some(prev) = highest.filter(|&prev| index.serial < prev) {
            return Err(LoadError::Rollback {
                got: index.serial,
                highest: prev,
            });
        }
        let next_serial = highest.map_or(index.serial, |prev| prev.max(index.serial));
        let previous_active = state.and_then(|s| s.active);
        self.persist_verified_with(
            bytes,
            signature,
            next_serial,
            previous_active.as_ref(),
            write_file,
        )?;
        self.highest_serial = Some(next_serial);
        let stale_warning = stale_warning_at(&index, now_unix);
        Ok(Catalog {
            index: Arc::new(index),
            from_cache: false,
            stale_warning,
        })
    }

    /// Loads and re-verifies the cached copy from this store's namespace, checking serial floor.
    pub fn load_cached(&mut self, now_unix: i64) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        let Some(publish) = PublishGuard::acquire_if_present(&self.cache_dir)? else {
            return Err(LoadError::Fetch(format!(
                "{}: not found",
                self.cache_dir.join(CACHE_INDEX).display()
            )));
        };
        self.load_cached_locked(&publish, now_unix)
    }

    /// Loads and re-verifies the cached copy while the caller holds [`PublishGuard`].
    pub(super) fn load_cached_locked(
        &mut self,
        publish: &PublishGuard,
        now_unix: i64,
    ) -> Result<Catalog, LoadError> {
        self.require_keys()?;
        let state = read_state_locked(&self.cache_dir, publish)?;
        let (index_path, sig_path) = match state.as_ref().and_then(|s| s.active.as_ref()) {
            Some(active) => (
                self.cache_dir.join(active.index_name()),
                self.cache_dir.join(active.signature_name()),
            ),
            None => (
                self.cache_dir.join(CACHE_INDEX),
                self.cache_dir.join(CACHE_SIG),
            ),
        };
        let bytes = fetch::read_bounded_file(
            &index_path,
            index_v2::MAX_INDEX,
            tr("The mod registry index is too large.").into(),
        )
        .map_err(|e| LoadError::Fetch(e.into_message()))?;
        let sig_bytes = fetch::read_bounded_file(
            &sig_path,
            index_v2::MAX_SIGNATURE,
            tr("The mod registry signature is too large.").into(),
        )
        .map_err(|e| LoadError::Fetch(e.into_message()))?;
        let signature = String::from_utf8(sig_bytes)
            .map_err(|e| LoadError::BadSignature(format!("invalid UTF-8 signature: {e}")))?;

        let index = self.verify_payload(&bytes, &signature)?;
        let highest = combine_serial(
            self.highest_serial,
            state.as_ref().map(|s| s.highest_serial),
        );
        if let Some(prev) = highest.filter(|&prev| index.serial < prev) {
            return Err(LoadError::Rollback {
                got: index.serial,
                highest: prev,
            });
        }
        self.highest_serial = Some(highest.map_or(index.serial, |prev| prev.max(index.serial)));
        let stale_warning = stale_warning_at(&index, now_unix);
        Ok(Catalog {
            index: Arc::new(index),
            from_cache: true,
            stale_warning,
        })
    }

    #[cfg(test)]
    pub(super) fn active_cache_paths(&self) -> Result<Option<(PathBuf, PathBuf)>, LoadError> {
        let Some(state) = read_state_in(&self.cache_dir)? else {
            return Ok(None);
        };
        let Some(active) = state.active else {
            return Ok(None);
        };
        Ok(Some((
            self.cache_dir.join(active.index_name()),
            self.cache_dir.join(active.signature_name()),
        )))
    }

    fn require_keys(&self) -> Result<(), LoadError> {
        if !self.keys.iter().any(|key| !key.trim().is_empty()) {
            return Err(LoadError::KeyNotConfigured);
        }
        Ok(())
    }

    fn persist_verified_with<W>(
        &self,
        bytes: &[u8],
        signature: &str,
        serial: u64,
        previous_active: Option<&ActiveCache>,
        mut write_file: W,
    ) -> Result<(), LoadError>
    where
        W: FnMut(PublishStep, &Path, &[u8]) -> Result<(), LoadError>,
    {
        ensure_durable_dir(&self.cache_dir)?;
        let next = ActiveCache {
            snapshot: next_snapshot_id(serial).map_err(LoadError::Fetch)?,
        };
        let index_path = self.cache_dir.join(next.index_name());
        let sig_path = self.cache_dir.join(next.signature_name());
        let state_path = self.cache_dir.join(STATE_FILE);

        if let Err(err) = write_file(PublishStep::Index, &index_path, bytes) {
            let _ = fs::remove_file(&index_path);
            return Err(err);
        }
        if let Err(err) = write_file(PublishStep::Signature, &sig_path, signature.as_bytes()) {
            let _ = fs::remove_file(&index_path);
            let _ = fs::remove_file(&sig_path);
            return Err(err);
        }
        let state_json = serde_json::to_vec(&PersistedState {
            highest_serial: serial,
            active: Some(next.clone()),
        })
        .map_err(|e| LoadError::CorruptState(e.to_string()))?;
        // Keep both old and new snapshots on state.json error because rename may have succeeded.
        write_file(PublishStep::State, &state_path, &state_json)?;
        self.prune_inactive_snapshots(&next, previous_active);
        Ok(())
    }

    fn prune_inactive_snapshots(
        &self,
        active: &ActiveCache,
        previous_active: Option<&ActiveCache>,
    ) {
        if let Some(old) = previous_active.filter(|old| **old != *active) {
            let _ = fs::remove_file(self.cache_dir.join(old.index_name()));
            let _ = fs::remove_file(self.cache_dir.join(old.signature_name()));
        }
        // Only registry-v3 writers share the cross-process publish lock; never sweep v2 orphans.
        if self.schema != index_v2::SCHEMA_V3 {
            return;
        }
        let keep_index = active.index_name();
        let keep_sig = active.signature_name();
        let Ok(entries) = fs::read_dir(&self.cache_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name == keep_index || name == keep_sig {
                continue;
            }
            let stem = name
                .strip_suffix(".json.minisig")
                .or_else(|| name.strip_suffix(".json"));
            if stem.is_some_and(valid_snapshot_id) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub(super) fn read_state_locked(
    cache_dir: &Path,
    _publish: &PublishGuard,
) -> Result<Option<PersistedState>, LoadError> {
    read_state_in(cache_dir)
}

fn read_state_in(cache_dir: &Path) -> Result<Option<PersistedState>, LoadError> {
    let state_path = cache_dir.join(STATE_FILE);
    match fs::read_to_string(&state_path) {
        Ok(text) => {
            let stored: StoredState =
                serde_json::from_str(&text).map_err(|e| LoadError::CorruptState(e.to_string()))?;
            // Keep the serial floor even when the snapshot pointer cannot be parsed.
            let active = stored
                .active
                .and_then(|value| serde_json::from_value::<ActiveCache>(value).ok())
                .filter(|active| valid_snapshot_id(&active.snapshot));
            Ok(Some(PersistedState {
                highest_serial: stored.highest_serial,
                active,
            }))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LoadError::CorruptState(error.to_string())),
    }
}

fn combine_serial(memory: Option<u64>, disk: Option<u64>) -> Option<u64> {
    match (memory, disk) {
        (Some(mem), Some(disk)) => Some(mem.max(disk)),
        (Some(mem), None) => Some(mem),
        (None, Some(disk)) => Some(disk),
        (None, None) => None,
    }
}

fn next_snapshot_id(serial: u64) -> Result<String, String> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|e| format!("random snapshot id: {e}"))?;
    let hex: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("snapshot-{serial}-{hex}"))
}

fn stale_warning_at(index: &Index, now_unix: i64) -> Option<String> {
    index.is_stale_at(now_unix).then(|| {
        trf(
            "The mod registry index was last updated on {date} and may be out of date.",
            &[("date", &index.generated)],
        )
    })
}
