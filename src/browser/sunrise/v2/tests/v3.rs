use super::super::*;
use super::{load_fixture, read_request_path, signed, write_http_response};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

fn fixtures_v3() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/smod/tests/index_v3")
}

fn load_fixture_v3(name: &str) -> (Vec<u8>, Vec<u8>) {
    let bytes = fs::read(fixtures_v3().join(name)).unwrap();
    let sig = fs::read(fixtures_v3().join(format!("{name}.minisig"))).unwrap();
    (bytes, sig)
}

fn v3_test_key() -> String {
    fs::read_to_string(fixtures_v3().join("test.pub"))
        .unwrap()
        .trim()
        .to_owned()
}

fn now_2026_12_21() -> i64 {
    index_v2::parse_rfc3339_utc("2026-12-21T00:00:00Z").unwrap()
}

struct DualServer {
    endpoints: Endpoints,
    v2_hits: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    addr: std::net::SocketAddr,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl DualServer {
    fn spawn(v3_reply: (&'static str, Vec<u8>), v2_reply: (&'static str, Vec<u8>)) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let v2_hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let hits_bg = Arc::clone(&v2_hits);
        let stop_bg = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    break;
                };
                let path = read_request_path(&stream);
                match path.as_str() {
                    "/v3/index.signed" => write_http_response(&mut stream, v3_reply.0, &v3_reply.1),
                    "/v2/index.signed" => {
                        hits_bg.fetch_add(1, Ordering::SeqCst);
                        write_http_response(&mut stream, v2_reply.0, &v2_reply.1);
                    }
                    _ => write_http_response(&mut stream, "404 Not Found", b"missing"),
                }
            }
        });
        Self {
            endpoints: Endpoints::V3 {
                primary: format!("http://{addr}/v3/index.signed"),
                fallback_v2: Some(format!("http://{addr}/v2/index.signed")),
            },
            v2_hits,
            stop,
            addr,
            handle: Some(handle),
        }
    }

    fn v2_hits(&self) -> usize {
        self.v2_hits.load(Ordering::SeqCst)
    }
}

impl Drop for DualServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn env_override_precedence_matches_v3_contract() {
    assert_eq!(
        resolve_endpoints(None, None),
        Endpoints::V3 {
            primary: INDEX_V3_URL.into(),
            fallback_v2: Some(INDEX_URL.into()),
        }
    );
    assert_eq!(
        resolve_endpoints(Some(String::new()), Some(String::new())),
        Endpoints::V3 {
            primary: INDEX_V3_URL.into(),
            fallback_v2: Some(INDEX_URL.into()),
        }
    );
    assert_eq!(
        resolve_endpoints(Some("https://x.test/v3".into()), None),
        Endpoints::V3 {
            primary: "https://x.test/v3".into(),
            fallback_v2: None,
        }
    );
    assert_eq!(
        resolve_endpoints(
            Some("https://x.test/v3".into()),
            Some("https://x.test/v2".into())
        ),
        Endpoints::V3 {
            primary: "https://x.test/v3".into(),
            fallback_v2: Some("https://x.test/v2".into()),
        }
    );
    assert_eq!(
        resolve_endpoints(None, Some("https://x.test/v2".into())),
        Endpoints::V2Only("https://x.test/v2".into())
    );
}

#[test]
fn v3_http_load_verifies_multiline_builds_persists_to_registry_v3_and_updates_revision() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let server = DualServer::spawn(
        ("200 OK", signed(&v3_bytes, &v3_sig)),
        ("404 Not Found", vec![]),
    );

    let slot = LoadedSlot::new();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &server.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let catalog = newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap();
    assert!(!catalog.from_cache);
    assert_eq!(catalog.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(catalog.index.serial, 100);
    assert_eq!(
        catalog.index.build("26.3-0.1.0").unwrap().game_line(),
        Some("26.3")
    );
    assert_eq!(
        catalog
            .index
            .build("nightly-26.4-2026-12-20-1a2b3c4")
            .unwrap()
            .game_line(),
        Some("26.4")
    );
    assert_eq!(
        catalog
            .index
            .build("dev-26.4.1-2026-12-20-2b3c4d5")
            .unwrap()
            .game_line(),
        Some("26.4.1")
    );
    assert_eq!(slot.revision.get(), Some((3, 100)));
    assert!(cache_v3.join(STATE_FILE).exists());
    assert!(!cache_v2.join(STATE_FILE).exists());
    assert_eq!(server.v2_hits(), 0);
    let active = slot
        .state
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .active_source
        .clone();
    assert!(active.ends_with("/v3/index.signed"), "{active}");
}

#[test]
fn v3_pre_latch_404_falls_back_to_v2_and_equal_serial_migration_latches_v3() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");

    // Pre-latch: v3 returns 404, cleanly falling back to v2/index.signed.
    let pre_latch = DualServer::spawn(
        ("404 Not Found", b"not published yet".to_vec()),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let slot = LoadedSlot::new();
    let ctx_v2 = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &pre_latch.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let v2_cat = newest_known_in(&slot, &ctx_v2, fetch::fetch_raw).unwrap();
    assert_eq!(v2_cat.index.schema, index_v2::SCHEMA);
    assert_eq!(v2_cat.index.serial, 100);
    assert_eq!(slot.revision.get(), Some((2, 100)));
    assert!(cache_v2.join(STATE_FILE).exists());
    assert!(!cache_v3.join(STATE_FILE).exists());
    assert_eq!(pre_latch.v2_hits(), 1);
    assert!(slot
        .state
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .active_source
        .ends_with("/v2/index.signed"));

    // Equal-serial migration: v3 publishes at the same serial 100, latches v3, bumps revision.
    let migrate = DualServer::spawn(
        ("200 OK", signed(&v3_bytes, &v3_sig)),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let ctx_v3 = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &migrate.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let v3_cat = newest_known_in(&slot, &ctx_v3, fetch::fetch_raw).unwrap();
    assert_eq!(v3_cat.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(v3_cat.index.serial, 100);
    assert_eq!(slot.revision.get(), Some((3, 100)));
    assert!(cache_v3.join(STATE_FILE).exists());
    assert_eq!(migrate.v2_hits(), 0);
}

#[test]
fn v3_bad_200_responses_are_hard_errors_and_never_fall_back_to_v2() {
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");
    let v2_body = signed(&v2_bytes, &v2_sig);

    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let mut tampered_bytes = v3_bytes.clone();
    tampered_bytes[0] ^= 0x01;
    let (_, wrong_key_sig) = load_fixture("two-ports-index.json");
    let (wrong_dom_bytes, wrong_dom_sig) = load_fixture_v3("v3-wrong-domain.json");
    let (v2_as_v3_bytes, v2_as_v3_sig) = load_fixture_v3("v2-signed-as-v3.json");

    let cases: [(&str, Vec<u8>, bool); 5] = [
        ("tampered", signed(&tampered_bytes, &v3_sig), true),
        ("wrong-key", signed(&v3_bytes, &wrong_key_sig), true),
        (
            "wrong-domain",
            signed(&wrong_dom_bytes, &wrong_dom_sig),
            true,
        ),
        (
            "v2-signed-as-v3",
            signed(&v2_as_v3_bytes, &v2_as_v3_sig),
            false,
        ),
        ("truncated", b"line1\nline2\nline3\n".to_vec(), true),
    ];

    for (label, bad_v3_body, expect_bad_sig) in cases {
        let temp = tempfile::tempdir().unwrap();
        let cache_v3 = temp.path().join(CACHE_DIR_V3);
        let cache_v2 = temp.path().join(CACHE_DIR);
        let server = DualServer::spawn(("200 OK", bad_v3_body), ("200 OK", v2_body.clone()));
        let slot = LoadedSlot::new();
        let ctx = RefreshContext {
            cache_dir_v3: &cache_v3,
            cache_dir_v2: &cache_v2,
            keys: &keys,
            endpoints: &server.endpoints,
            force_refresh: true,
            now_unix: now_2026_12_21(),
        };
        let err = newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap_err();
        if expect_bad_sig {
            assert!(
                matches!(err, LoadError::BadSignature(_)),
                "{label}: expected BadSignature, got {err:?}"
            );
        } else {
            assert!(
                matches!(err, LoadError::Malformed(_)),
                "{label}: expected Malformed, got {err:?}"
            );
        }
        assert_eq!(server.v2_hits(), 0, "{label}: must never fall back to v2");
        assert!(!cache_v3.join(STATE_FILE).exists());
    }
}

#[test]
fn v3_serial_rollback_below_v2_floor_fails_without_v2_fallback_or_masking() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");
    let (v3_99_bytes, v3_99_sig) = load_fixture_v3("v3-serial-99.json");

    // Seed registry-v2/ at serial 100.
    Store::new(cache_v2.clone(), &keys)
        .accept_raw_bytes(&v2_bytes, &v2_sig, now_2026_12_21())
        .unwrap();

    let server = DualServer::spawn(
        ("200 OK", signed(&v3_99_bytes, &v3_99_sig)),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let slot = LoadedSlot::new();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &server.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let err = newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap_err();
    assert_eq!(
        err,
        LoadError::Rollback {
            got: 99,
            highest: 100
        }
    );
    assert_eq!(server.v2_hits(), 0);
    assert!(!cache_v3.join(STATE_FILE).exists());
}

#[test]
fn post_latch_v3_404_and_5xx_never_downgrade_to_v2() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");

    // Latch v3 at serial 100.
    Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_bytes, &v3_sig, now_2026_12_21())
        .unwrap();

    // Post-latch 404: never hits v2, serves verified local v3 cache.
    let srv_404 = DualServer::spawn(
        ("404 Not Found", b"gone".to_vec()),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let slot = LoadedSlot::new();
    let ctx_404 = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &srv_404.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let cached = newest_known_in(&slot, &ctx_404, fetch::fetch_raw).unwrap();
    assert!(cached.from_cache);
    assert_eq!(cached.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(cached.index.serial, 100);
    assert_eq!(srv_404.v2_hits(), 0);

    // Post-latch 404 with no v3 snapshot file: returns Fetch error, still never hits v2.
    let (snap_idx, snap_sig) = Store::new_v3(cache_v3.clone(), &keys)
        .active_cache_paths()
        .unwrap()
        .unwrap();
    fs::remove_file(snap_idx).unwrap();
    fs::remove_file(snap_sig).unwrap();
    let err = newest_known_in(&LoadedSlot::new(), &ctx_404, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert_eq!(srv_404.v2_hits(), 0);
}

#[test]
fn v3_5xx_error_does_not_fetch_v2_over_network_and_uses_local_cache_only() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");

    let srv_500 = DualServer::spawn(
        ("500 Internal Server Error", b"boom".to_vec()),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &srv_500.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };

    // Pre-latch with empty local cache: fails with Fetch without contacting v2.
    let err = newest_known_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert_eq!(srv_500.v2_hits(), 0);

    // Pre-latch with verified local v2 disk cache: serves cached v2 without contacting v2.
    Store::new(cache_v2.clone(), &keys)
        .accept_raw_bytes(&v2_bytes, &v2_sig, now_2026_12_21())
        .unwrap();
    let cached = newest_known_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap();
    assert!(cached.from_cache);
    assert_eq!(cached.index.schema, index_v2::SCHEMA);
    assert_eq!(cached.index.serial, 100);
    assert_eq!(srv_500.v2_hits(), 0);
}
