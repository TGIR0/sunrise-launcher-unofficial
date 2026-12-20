//! Signed v2 and v3 mod registry catalogue reader (`v3/index.signed` with pre-latch 404 fallback
//! to `v2/index.signed`).
//!
//! Verifies the minisign signature over the exact fetched (or cached) bytes against the built-in
//! registry key list before parsing, persists verified copies in isolated schema namespaces
//! (`mod-browser/registry-v3/` and `mod-browser/registry-v2/`), enforces monotonic `serial`
//! across migration, latches permanently to v3 once accepted, warns without failing on a stale
//! `generated` timestamp, and rejects malformed payloads whole with no salvage.
use crate::i18n::{tr, trf};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sunrise_launcher_smod::index_v2::{self, Index, VerifyError};

mod fetch;
mod store;

pub(crate) use fetch::FetchError;
#[cfg(test)]
use fetch::{split_signed, write_atomic};
pub use store::Store;
use store::{read_state_locked, PublishGuard};
#[cfg(test)]
use store::{PublishStep, STATE_FILE};

/// Where the signed v2 registry publishes its index (GitHub Pages of sunrise-org/sunrise-mods).
pub const INDEX_URL: &str = sunrise_launcher_addresses::MOD_INDEX_V2;

/// Where the signed v3 multi-line registry publishes its index.
pub const INDEX_V3_URL: &str = sunrise_launcher_addresses::MOD_INDEX_V3;

/// Environment variable overriding [`INDEX_URL`] (HTTPS URL, local path, or debug loopback URL).
pub const ENV_OVERRIDE: &str = "SUNRISE_MOD_INDEX_V2";

/// Environment variable overriding [`INDEX_V3_URL`] (HTTPS URL, local path, or debug loopback URL).
pub const ENV_OVERRIDE_V3: &str = "SUNRISE_MOD_INDEX_V3";

/// How long an in-memory verified catalogue is reused before fetching again.
const FRESH: Duration = Duration::from_secs(600);

/// Dedicated v2 cache directory under the game home (isolated from v1's `sunrise-index.json`).
const CACHE_DIR: &str = "mod-browser/registry-v2";
/// Dedicated v3 cache directory under the game home (isolated from legacy v2 launchers).
const CACHE_DIR_V3: &str = "mod-browser/registry-v3";

/// The registry's index signing key, published as `registry/index-key.pub` in
/// sunrise-org/sunrise-mods.
pub const PRODUCTION_KEY: &str = crate::config::MOD_REGISTRY_KEY;

/// Built-in minisign public keys trusted to sign the mod registry catalogue.
#[cfg(not(any(test, feature = "capture-registry-key")))]
pub const REGISTRY_KEYS: &[&str] = &[PRODUCTION_KEY];

/// A capture build (window screenshots against fixture data) trusts only the disposable key it
/// was built with, never the production one, so it can't be mistaken for a player's launcher.
#[cfg(all(not(test), feature = "capture-registry-key"))]
pub const REGISTRY_KEYS: &[&str] = &[env!("SUNRISE_CAPTURE_REGISTRY_KEY")];

#[cfg(all(feature = "capture-registry-key", not(debug_assertions)))]
compile_error!("capture-registry-key is for debug capture builds only, never a release build");

/// Disposable test-only minisign public key; never compiled into non-test builds.
#[cfg(test)]
pub const REGISTRY_KEYS: &[&str] = &["RWSM0IpnOTNhKGM+MxjUjuctYPUzgBRDpKUFyXXIpJH6gHwgkpEL3mN8"];

/// Resolved registry endpoint plan derived from `SUNRISE_MOD_INDEX_V3` and `SUNRISE_MOD_INDEX_V2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Endpoints {
    V3 {
        primary: String,
        fallback_v2: Option<String>,
    },
    V2Only(String),
}

impl Endpoints {
    fn primary_url(&self) -> &str {
        match self {
            Self::V3 { primary, .. } => primary,
            Self::V2Only(url) => url,
        }
    }

    fn primary_schema(&self) -> u32 {
        match self {
            Self::V3 { .. } => index_v2::SCHEMA_V3,
            Self::V2Only(_) => index_v2::SCHEMA,
        }
    }

    fn source_for_schema(&self, schema: u32) -> Option<&str> {
        match (self, schema) {
            (Self::V3 { primary, .. }, index_v2::SCHEMA_V3) => Some(primary.as_str()),
            (Self::V3 { fallback_v2, .. }, _) => fallback_v2.as_deref(),
            (Self::V2Only(url), _) => Some(url.as_str()),
        }
    }
}

pub(crate) fn resolve_endpoints(env_v3: Option<String>, env_v2: Option<String>) -> Endpoints {
    let v3 = env_v3.filter(|v| !v.is_empty());
    let v2 = env_v2.filter(|v| !v.is_empty());
    match (v3, v2) {
        (None, None) => Endpoints::V3 {
            primary: INDEX_V3_URL.to_owned(),
            fallback_v2: Some(INDEX_URL.to_owned()),
        },
        (Some(primary), fallback_v2) => Endpoints::V3 {
            primary,
            fallback_v2,
        },
        (None, Some(v2_url)) => Endpoints::V2Only(v2_url),
    }
}

fn current_endpoints() -> Endpoints {
    resolve_endpoints(
        std::env::var(ENV_OVERRIDE_V3).ok(),
        std::env::var(ENV_OVERRIDE).ok(),
    )
}

/// A verified registry catalogue loaded from the network or from the verified disk cache.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub index: Arc<Index>,
    /// True when loaded from the verified last-good disk cache because the live fetch failed.
    pub from_cache: bool,
    /// Non-blocking warning when `index.generated` is stale; never prevents using the catalogue.
    pub stale_warning: Option<String>,
}

/// Why loading the signed registry catalogue failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// No registry public key is configured in this build.
    KeyNotConfigured,
    /// Fetching `index.signed` failed and no valid cached copy could be used.
    Fetch(String),
    /// The minisign signature over `index.json` failed verification.
    BadSignature(String),
    /// The signed `index.json` payload was malformed or violated schema rules (no salvage).
    Malformed(String),
    /// The verified index carried a lower `serial` than the highest previously accepted serial.
    Rollback { got: u64, highest: u64 },
    /// The persisted rollback state file exists on disk but could not be read or parsed.
    CorruptState(String),
}

impl From<VerifyError> for LoadError {
    fn from(error: VerifyError) -> Self {
        match error {
            VerifyError::KeyNotConfigured => Self::KeyNotConfigured,
            VerifyError::BadSignature(reason) => Self::BadSignature(reason),
            VerifyError::Malformed(reason) => Self::Malformed(reason),
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyNotConfigured => f.write_str(tr("Sunrise mod registry key not configured.")),
            Self::Fetch(reason) => f.write_str(reason),
            Self::BadSignature(_) => {
                f.write_str(tr("The mod registry index signature could not be verified."))
            }
            Self::Malformed(reason) => f.write_str(&trf(
                "The mod registry index is malformed: {reason}",
                &[("reason", reason)],
            )),
            Self::Rollback { got, highest } => f.write_str(&trf(
                "The mod registry returned an older index (serial {got}, expected at least {highest}).",
                &[("got", &got.to_string()), ("highest", &highest.to_string())],
            )),
            Self::CorruptState(reason) => f.write_str(&trf(
                "The mod registry state file could not be read: {reason}",
                &[("reason", reason)],
            )),
        }
    }
}

impl std::error::Error for LoadError {}

struct LoadedState {
    at: Instant,
    endpoints: Endpoints,
    active_source: String,
    catalog: Catalog,
    highest_serial: u64,
}

struct SavedCatalog {
    source: String,
    catalog: Catalog,
}

/// Lock-free atomic `(schema, serial)` pair readable from UI frames without waiting on refresh I/O.
struct RevisionCell {
    seq: AtomicU64,
    schema: AtomicU32,
    serial: AtomicU64,
    loaded: AtomicBool,
    write_lock: Mutex<()>,
}

impl RevisionCell {
    const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            schema: AtomicU32::new(0),
            serial: AtomicU64::new(0),
            loaded: AtomicBool::new(false),
            write_lock: Mutex::new(()),
        }
    }

    fn publish(&self, schema: u32, serial: u64) {
        let _guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1), Ordering::Release);
        self.schema.store(schema, Ordering::Release);
        self.serial.store(serial, Ordering::Release);
        self.loaded.store(true, Ordering::Release);
        self.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    fn get(&self) -> Option<(u32, u64)> {
        if !self.loaded.load(Ordering::Acquire) {
            return None;
        }
        loop {
            let before = self.seq.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let schema = self.schema.load(Ordering::Acquire);
            let serial = self.serial.load(Ordering::Acquire);
            std::sync::atomic::fence(Ordering::Acquire);
            let after = self.seq.load(Ordering::Acquire);
            if before == after {
                return Some((schema, serial));
            }
        }
    }
}

struct LoadedSlot {
    state: Mutex<Option<LoadedState>>,
    revision: RevisionCell,
}

impl LoadedSlot {
    const fn new() -> Self {
        Self {
            state: Mutex::new(None),
            revision: RevisionCell::new(),
        }
    }

    fn record(
        &self,
        guard: &mut Option<LoadedState>,
        endpoints: &Endpoints,
        active_source: &str,
        catalog: &Catalog,
    ) {
        let highest_serial = guard.as_ref().map_or(catalog.index.serial, |current| {
            current.highest_serial.max(catalog.index.serial)
        });
        *guard = Some(LoadedState {
            at: Instant::now(),
            endpoints: endpoints.clone(),
            active_source: active_source.to_owned(),
            catalog: catalog.clone(),
            highest_serial,
        });
        self.revision
            .publish(catalog.index.schema, catalog.index.serial);
    }
}

#[derive(Clone, Copy)]
struct RefreshContext<'a> {
    cache_dir_v3: &'a Path,
    cache_dir_v2: &'a Path,
    keys: &'a [&'a str],
    endpoints: &'a Endpoints,
    force_refresh: bool,
    now_unix: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeCachePolicy {
    None,
    V3OnlyIfLatched,
    V3OrPreLatchV2,
    V2Only,
}

struct RefreshFailure {
    error: LoadError,
    schema: u32,
    cache_policy: ChangeCachePolicy,
}

static LOADED: LoadedSlot = LoadedSlot::new();
/// The verified snapshot on disk, read by [`read_saved_index`] while nothing is loaded yet.
static SAVED: Mutex<Option<SavedCatalog>> = Mutex::new(None);
/// Serializes state checks and cache publication; lock order is `LOADED.state` -> `COMMIT_LOCK` -> file lock.
static COMMIT_LOCK: Mutex<()> = Mutex::new(());

/// The `(schema, serial)` of the verified catalogue held in memory, readable without locking I/O.
pub fn loaded_revision() -> Option<(u32, u64)> {
    LOADED.revision.get()
}

/// The serial of the verified catalogue held in memory, if one is loaded.
pub fn loaded_serial() -> Option<u64> {
    loaded_revision().map(|(_, serial)| serial)
}

/// The primary configured registry index address (`v3` by default, or the active env override).
pub fn location() -> String {
    current_endpoints().primary_url().to_owned()
}

/// The URL or path of the currently loaded catalogue (so `pages/...` resolves against `v3/` or `v2/`).
pub(crate) fn active_location() -> String {
    if let Some(source) = LOADED
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|state| state.active_source.clone())
    {
        return source;
    }
    if let Some(source) = SAVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|saved| saved.source.clone())
    {
        return source;
    }
    location()
}

/// The v2 catalogue cache folder under the game home.
pub fn cache_dir() -> PathBuf {
    crate::backend::game_home().join(CACHE_DIR)
}

/// The v3 catalogue cache folder under the game home.
pub fn cache_dir_v3() -> PathBuf {
    crate::backend::game_home().join(CACHE_DIR_V3)
}

/// Returns the last verified catalogue held in memory without network or disk I/O.
pub fn known_index() -> Option<Catalog> {
    LOADED
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|state| state.catalog.clone())
}

/// Reads the last verified catalogue on disk, when none is loaded this run, respecting the v3 latch.
pub fn read_saved_index() -> Option<Catalog> {
    if let Some(catalog) = known_index() {
        return Some(catalog);
    }
    let endpoints = current_endpoints();
    let now = now_unix_seconds();
    let v3_dir = cache_dir_v3();
    let v2_dir = cache_dir();
    let lock_target = match endpoints {
        Endpoints::V3 { .. } => &v3_dir,
        Endpoints::V2Only(_) => &v2_dir,
    };
    let publish = PublishGuard::acquire_if_present(lock_target).ok()??;
    let (saved, source) = match endpoints {
        Endpoints::V3 {
            primary,
            fallback_v2,
        } => match read_state_locked(&v3_dir, &publish) {
            Ok(Some(_)) => {
                let catalog = Store::new_v3(v3_dir, REGISTRY_KEYS)
                    .load_cached_locked(&publish, now)
                    .ok()?;
                (catalog, primary)
            }
            Err(_) => return None,
            Ok(None) => {
                let v2_url = fallback_v2?;
                let catalog = Store::new(v2_dir, REGISTRY_KEYS)
                    .load_cached_locked(&publish, now)
                    .ok()?;
                (catalog, v2_url)
            }
        },
        Endpoints::V2Only(v2_url) => {
            let catalog = Store::new(v2_dir, REGISTRY_KEYS)
                .load_cached_locked(&publish, now)
                .ok()?;
            (catalog, v2_url)
        }
    };
    drop(publish);
    *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = Some(SavedCatalog {
        source,
        catalog: saved.clone(),
    });
    Some(saved)
}

/// The catalogue to show without I/O: the one loaded this run, else the snapshot read from disk.
pub fn shown_index() -> Option<Catalog> {
    known_index().or_else(|| {
        SAVED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|saved| saved.catalog.clone())
    })
}

/// The project an installed registry row belongs to.
pub fn installed_project<'a>(
    index: &'a Index,
    entry: &crate::browser::installed::Entry,
) -> Option<&'a index_v2::Project> {
    if entry.mod_id.is_some() {
        return index.project(&entry.project);
    }
    let hash = entry.checksum.strip_prefix("SHA-256:")?;
    match index
        .releases_by_sha256(&entry.project, hash)
        .into_iter()
        .filter(|(_, release)| release.version == entry.version)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [(project, _)] => Some(project),
        _ => None,
    }
}

/// The newest release of `project` newer than `installed` that fits `build` and is not revoked/unfit.
pub fn newer_release<'a>(
    index: &Index,
    project: &'a index_v2::Project,
    installed: &str,
    build: &str,
    unfit: &std::collections::BTreeSet<String>,
) -> Option<&'a index_v2::Release> {
    use sunrise_launcher_smod::dependencies::parse_version;
    let installed = parse_version(installed).ok()?;
    project
        .releases
        .iter()
        .filter(|r| {
            r.fits_build(build)
                && index.revoked(&project.id, Some(&r.file.sha256)).is_none()
                && !unfit.contains(&r.file.sha256.to_ascii_lowercase())
        })
        .filter_map(|r| Some((parse_version(&r.version).ok()?, r)))
        .filter(|(v, _)| *v > installed)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r)
}

/// The verified catalogue's index, when one can be read.
pub fn current_index() -> Option<Arc<Index>> {
    index().ok().map(|catalog| catalog.index)
}

/// Returns the verified catalogue, reusing an in-memory copy from the last ten minutes.
pub fn index() -> Result<Catalog, LoadError> {
    load_process_index(false)
}

/// Forces a fresh fetch and verification of the catalogue against [`REGISTRY_KEYS`].
pub fn refreshed_index() -> Result<Catalog, LoadError> {
    load_process_index(true)
}

/// The verified catalogue an install, update or provider switch plans against.
pub fn change_index() -> Result<Catalog, LoadError> {
    load_change_index(false)
}

/// Forces a fresh fetch and verification of the mutation catalogue against [`REGISTRY_KEYS`].
pub fn refreshed_change_index() -> Result<Catalog, LoadError> {
    load_change_index(true)
}

fn load_change_index(force_refresh: bool) -> Result<Catalog, LoadError> {
    load_change_index_with_keys(REGISTRY_KEYS, force_refresh, now_unix_seconds())
}

fn load_change_index_with_keys(
    keys: &[&str],
    force_refresh: bool,
    now_unix: i64,
) -> Result<Catalog, LoadError> {
    let endpoints = current_endpoints();
    let cache_v3 = cache_dir_v3();
    let cache_v2 = cache_dir();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys,
        endpoints: &endpoints,
        force_refresh,
        now_unix,
    };
    change_index_in(&LOADED, &ctx, fetch::fetch_raw)
}

#[cfg(test)]
pub(crate) fn test_refreshed_change_index_with_keys(
    keys: &[&str],
    now_unix: i64,
) -> Result<Catalog, LoadError> {
    load_change_index_with_keys(keys, true, now_unix)
}

#[cfg(test)]
pub(crate) fn test_seed_v3_cache_with_keys(
    keys: &[&str],
    now_unix: i64,
) -> Result<Catalog, LoadError> {
    let endpoints = current_endpoints();
    let cache_v3 = cache_dir_v3();
    let cache_v2 = cache_dir();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys,
        endpoints: &endpoints,
        force_refresh: true,
        now_unix,
    };
    newest_known_in(&LOADED, &ctx, fetch::fetch_raw)
}

fn change_index_in<F>(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    fetch: F,
) -> Result<Catalog, LoadError>
where
    F: FnMut(&str) -> Result<(Vec<u8>, Vec<u8>), FetchError>,
{
    match refresh_in_outcome(slot, ctx, fetch) {
        Ok(catalog) => Ok(catalog),
        Err(RefreshFailure {
            error: error @ LoadError::Fetch(_),
            cache_policy,
            ..
        }) => load_change_cache(slot, ctx, error, cache_policy),
        Err(failure) => Err(failure.error),
    }
}

fn load_change_cache(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    fetch_error: LoadError,
    cache_policy: ChangeCachePolicy,
) -> Result<Catalog, LoadError> {
    if cache_policy == ChangeCachePolicy::None {
        return Err(fetch_error);
    }
    let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let publish = PublishGuard::acquire(lock_dir_for_endpoints(ctx))?;
    let allowed_schema = match cache_policy {
        ChangeCachePolicy::None => None,
        ChangeCachePolicy::V2Only => Some(index_v2::SCHEMA),
        ChangeCachePolicy::V3OnlyIfLatched => read_state_locked(ctx.cache_dir_v3, &publish)?
            .is_some()
            .then_some(index_v2::SCHEMA_V3),
        ChangeCachePolicy::V3OrPreLatchV2 => {
            if read_state_locked(ctx.cache_dir_v3, &publish)?.is_some() {
                Some(index_v2::SCHEMA_V3)
            } else {
                Some(index_v2::SCHEMA)
            }
        }
    };
    let Some(schema) = allowed_schema else {
        return Err(fetch_error);
    };
    let cache_dir = cache_dir_for_schema(ctx, schema);
    let disk_highest = read_state_locked(cache_dir, &publish)?.map(|state| state.highest_serial);
    if let Some(state) = guard.as_ref().filter(|state| {
        state.endpoints == *ctx.endpoints
            && state.catalog.index.schema == schema
            && disk_highest.is_none_or(|highest| state.catalog.index.serial >= highest)
    }) {
        return Ok(Catalog {
            from_cache: true,
            ..state.catalog.clone()
        });
    }
    let prev_highest = guard.as_ref().map(|state| state.highest_serial);
    match load_cached_for_schema_locked(ctx, &publish, schema, prev_highest) {
        Ok(catalog) => Ok(catalog),
        Err(
            err @ (LoadError::KeyNotConfigured
            | LoadError::Rollback { .. }
            | LoadError::CorruptState(_)),
        ) => Err(err),
        Err(_) => Err(fetch_error),
    }
}

fn load_process_index(force_refresh: bool) -> Result<Catalog, LoadError> {
    let endpoints = current_endpoints();
    let cache_v3 = cache_dir_v3();
    let cache_v2 = cache_dir();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: REGISTRY_KEYS,
        endpoints: &endpoints,
        force_refresh,
        now_unix: now_unix_seconds(),
    };
    newest_known_in(&LOADED, &ctx, fetch::fetch_raw)
}

/// Like [`refresh_in`], except a rollback keeps a verified copy meeting the durable schema and floor.
fn newest_known_in<F>(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    fetch: F,
) -> Result<Catalog, LoadError>
where
    F: FnMut(&str) -> Result<(Vec<u8>, Vec<u8>), FetchError>,
{
    match refresh_in_outcome(slot, ctx, fetch) {
        Ok(catalog) => Ok(catalog),
        Err(RefreshFailure {
            error: LoadError::Rollback { got, highest },
            schema: failed_schema,
            ..
        }) => recover_rollback(slot, ctx, got, highest, failed_schema),
        Err(failure) => Err(failure.error),
    }
}

fn durable_floor_and_latch(
    ctx: &RefreshContext<'_>,
    publish: &PublishGuard,
    in_memory_highest: Option<u64>,
    reported_highest: u64,
) -> Result<(bool, u64), LoadError> {
    let (v3_latched, disk_floor) = match ctx.endpoints {
        Endpoints::V3 { .. } => match read_state_locked(ctx.cache_dir_v3, publish)? {
            Some(v3_state) => (true, Some(v3_state.highest_serial)),
            None => (
                false,
                read_state_locked(ctx.cache_dir_v2, publish)?.map(|state| state.highest_serial),
            ),
        },
        Endpoints::V2Only(_) => (
            false,
            read_state_locked(ctx.cache_dir_v2, publish)?.map(|state| state.highest_serial),
        ),
    };
    let floor = [Some(reported_highest), in_memory_highest, disk_floor]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(reported_highest);
    Ok((v3_latched, floor))
}

fn recover_rollback(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    got: u64,
    reported_highest: u64,
    failed_schema: u32,
) -> Result<Catalog, LoadError> {
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let publish = PublishGuard::acquire(lock_dir_for_endpoints(ctx))?;
    let in_memory_highest = guard.as_ref().map(|state| state.highest_serial);
    let (v3_latched, durable_floor) =
        durable_floor_and_latch(ctx, &publish, in_memory_highest, reported_highest)?;
    let required_schema = match ctx.endpoints {
        Endpoints::V2Only(_) => index_v2::SCHEMA,
        Endpoints::V3 { .. } if v3_latched || failed_schema == index_v2::SCHEMA_V3 => {
            index_v2::SCHEMA_V3
        }
        Endpoints::V3 { .. } => index_v2::SCHEMA,
    };
    if let Some(catalog) = guard
        .as_ref()
        .filter(|state| {
            state.endpoints == *ctx.endpoints
                && state.catalog.index.schema == required_schema
                && state.catalog.index.serial >= durable_floor
                && state.catalog.index.serial > got
        })
        .map(|state| state.catalog.clone())
    {
        return Ok(Catalog {
            from_cache: false,
            ..catalog
        });
    }
    let rollback = LoadError::Rollback {
        got,
        highest: durable_floor,
    };
    let cached =
        match load_cached_for_schema_locked(ctx, &publish, required_schema, Some(durable_floor)) {
            Ok(cached) if cached.index.serial >= durable_floor && cached.index.serial > got => {
                cached
            }
            Ok(_) => return Err(rollback),
            Err(err @ (LoadError::KeyNotConfigured | LoadError::CorruptState(_))) => {
                return Err(err);
            }
            Err(_) => return Err(rollback),
        };
    let recovered = Catalog {
        from_cache: false,
        ..cached
    };
    if let Some(source) = ctx.endpoints.source_for_schema(required_schema) {
        slot.record(&mut guard, ctx.endpoints, source, &recovered);
    }
    Ok(recovered)
}

fn lock_dir_for_endpoints<'a>(ctx: &RefreshContext<'a>) -> &'a Path {
    match ctx.endpoints {
        Endpoints::V3 { .. } => ctx.cache_dir_v3,
        Endpoints::V2Only(_) => ctx.cache_dir_v2,
    }
}

fn cache_dir_for_schema<'a>(ctx: &RefreshContext<'a>, schema: u32) -> &'a Path {
    if schema == index_v2::SCHEMA_V3 {
        ctx.cache_dir_v3
    } else {
        ctx.cache_dir_v2
    }
}

fn load_cached_for_schema_locked(
    ctx: &RefreshContext<'_>,
    publish: &PublishGuard,
    schema: u32,
    prev_highest: Option<u64>,
) -> Result<Catalog, LoadError> {
    if schema == index_v2::SCHEMA_V3 {
        Store::with_highest_serial_v3(ctx.cache_dir_v3.to_path_buf(), ctx.keys, prev_highest)
            .load_cached_locked(publish, ctx.now_unix)
    } else {
        Store::with_highest_serial(ctx.cache_dir_v2.to_path_buf(), ctx.keys, prev_highest)
            .load_cached_locked(publish, ctx.now_unix)
    }
}

#[cfg(test)]
fn refresh_in<F>(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    fetch: F,
) -> Result<Catalog, LoadError>
where
    F: FnMut(&str) -> Result<(Vec<u8>, Vec<u8>), FetchError>,
{
    refresh_in_outcome(slot, ctx, fetch).map_err(|failure| failure.error)
}

fn fresh_in_memory(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
) -> Result<Option<Catalog>, RefreshFailure> {
    if ctx.force_refresh {
        return Ok(None);
    }
    let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = guard.as_ref() else {
        return Ok(None);
    };
    if state.endpoints != *ctx.endpoints || state.at.elapsed() >= FRESH {
        return Ok(None);
    }
    if matches!(ctx.endpoints, Endpoints::V3 { .. })
        && state.catalog.index.schema < index_v2::SCHEMA_V3
        && is_v3_latched(ctx.cache_dir_v3).map_err(|error| RefreshFailure {
            error,
            schema: index_v2::SCHEMA_V3,
            cache_policy: ChangeCachePolicy::None,
        })?
    {
        return Ok(None);
    }
    Ok(Some(state.catalog.clone()))
}

fn refresh_in_outcome<F>(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    mut fetch: F,
) -> Result<Catalog, RefreshFailure>
where
    F: FnMut(&str) -> Result<(Vec<u8>, Vec<u8>), FetchError>,
{
    if !has_configured_key(ctx.keys) {
        return Err(RefreshFailure {
            error: LoadError::KeyNotConfigured,
            schema: ctx.endpoints.primary_schema(),
            cache_policy: ChangeCachePolicy::None,
        });
    }
    if let Some(fresh) = fresh_in_memory(slot, ctx)? {
        return Ok(fresh);
    }

    match ctx.endpoints {
        Endpoints::V2Only(v2_source) => {
            let fetched = fetch(v2_source);
            commit_v2(slot, ctx, v2_source, fetched).map_err(|error| RefreshFailure {
                error,
                schema: index_v2::SCHEMA,
                cache_policy: ChangeCachePolicy::V2Only,
            })
        }
        Endpoints::V3 {
            primary,
            fallback_v2,
        } => match fetch(primary) {
            Ok((bytes, sig_bytes)) => commit_v3_live(slot, ctx, primary, &bytes, &sig_bytes)
                .map_err(|error| RefreshFailure {
                    error,
                    schema: index_v2::SCHEMA_V3,
                    cache_policy: ChangeCachePolicy::V3OnlyIfLatched,
                }),
            Err(FetchError::MissingSignature(reason)) => Err(RefreshFailure {
                error: LoadError::BadSignature(reason),
                schema: index_v2::SCHEMA_V3,
                cache_policy: ChangeCachePolicy::None,
            }),
            Err(FetchError::NotFound(reason)) => {
                handle_v3_not_found(slot, ctx, fallback_v2.as_deref(), reason, fetch)
            }
            Err(FetchError::Other(reason)) => handle_v3_fetch_other(ctx, reason),
        },
    }
}

fn commit_v2(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    v2_source: &str,
    fetched: Result<(Vec<u8>, Vec<u8>), FetchError>,
) -> Result<Catalog, LoadError> {
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let prev_highest = guard.as_ref().map(|state| state.highest_serial);
    let mut store =
        Store::with_highest_serial(ctx.cache_dir_v2.to_path_buf(), ctx.keys, prev_highest);
    let catalog = store.load_from_fetch_result(fetched, ctx.now_unix)?;
    slot.record(&mut guard, ctx.endpoints, v2_source, &catalog);
    Ok(catalog)
}

fn commit_v3_live(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    v3_source: &str,
    bytes: &[u8],
    sig_bytes: &[u8],
) -> Result<Catalog, LoadError> {
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let prev_highest = guard.as_ref().map(|state| state.highest_serial);
    let mut store =
        Store::with_highest_serial_v3(ctx.cache_dir_v3.to_path_buf(), ctx.keys, prev_highest)
            .with_v2_floor_dir(ctx.cache_dir_v2.to_path_buf());
    let catalog = store.accept_raw_bytes(bytes, sig_bytes, ctx.now_unix)?;
    slot.record(&mut guard, ctx.endpoints, v3_source, &catalog);
    Ok(catalog)
}

fn is_v3_latched(cache_dir_v3: &Path) -> Result<bool, LoadError> {
    let Some(publish) = PublishGuard::acquire_if_present(cache_dir_v3)? else {
        return Ok(false);
    };
    Ok(read_state_locked(cache_dir_v3, &publish)?.is_some())
}

fn handle_v3_not_found<F>(
    slot: &LoadedSlot,
    ctx: &RefreshContext<'_>,
    fallback_v2: Option<&str>,
    reason: String,
    mut fetch: F,
) -> Result<Catalog, RefreshFailure>
where
    F: FnMut(&str) -> Result<(Vec<u8>, Vec<u8>), FetchError>,
{
    let v3_fail = |error, cache_policy| RefreshFailure {
        error,
        schema: index_v2::SCHEMA_V3,
        cache_policy,
    };
    if is_v3_latched(ctx.cache_dir_v3).map_err(|e| v3_fail(e, ChangeCachePolicy::None))? {
        return Err(v3_fail(
            LoadError::Fetch(reason),
            ChangeCachePolicy::V3OnlyIfLatched,
        ));
    }
    let Some(v2_source) = fallback_v2 else {
        return Err(v3_fail(
            LoadError::Fetch(reason),
            ChangeCachePolicy::V3OnlyIfLatched,
        ));
    };
    let v2_fetched = fetch(v2_source);
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    let publish =
        PublishGuard::acquire(ctx.cache_dir_v3).map_err(|e| v3_fail(e, ChangeCachePolicy::None))?;
    // Re-check latch under lock in case another refresh committed v3 while v2 was in flight.
    if read_state_locked(ctx.cache_dir_v3, &publish)
        .map_err(|e| v3_fail(e, ChangeCachePolicy::None))?
        .is_some()
    {
        return Err(v3_fail(
            LoadError::Fetch(reason),
            ChangeCachePolicy::V3OnlyIfLatched,
        ));
    }
    let prev_highest = guard.as_ref().map(|state| state.highest_serial);
    let mut store =
        Store::with_highest_serial(ctx.cache_dir_v2.to_path_buf(), ctx.keys, prev_highest);
    let catalog = store
        .load_from_fetch_result_locked(&publish, v2_fetched, ctx.now_unix)
        .map_err(|error| RefreshFailure {
            error,
            schema: index_v2::SCHEMA,
            cache_policy: ChangeCachePolicy::V3OrPreLatchV2,
        })?;
    slot.record(&mut guard, ctx.endpoints, v2_source, &catalog);
    Ok(catalog)
}

fn handle_v3_fetch_other(
    ctx: &RefreshContext<'_>,
    reason: String,
) -> Result<Catalog, RefreshFailure> {
    let _ = is_v3_latched(ctx.cache_dir_v3).map_err(|error| RefreshFailure {
        error,
        schema: index_v2::SCHEMA_V3,
        cache_policy: ChangeCachePolicy::None,
    })?;
    Err(RefreshFailure {
        error: LoadError::Fetch(reason),
        schema: index_v2::SCHEMA_V3,
        cache_policy: ChangeCachePolicy::V3OnlyIfLatched,
    })
}

fn has_configured_key(keys: &[&str]) -> bool {
    keys.iter().any(|key| !key.trim().is_empty())
}

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
