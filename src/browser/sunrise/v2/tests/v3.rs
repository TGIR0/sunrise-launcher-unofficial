use super::super::*;
use super::{load_fixture, read_request_path, signed, write_http_response};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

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
    let (wrong_dom_bytes, wrong_dom_sig) = load_fixture_v3("v3-wrong-domain.json");
    let (v2_as_v3_bytes, v2_as_v3_sig) = load_fixture_v3("v2-signed-as-v3.json");

    let cases: [(&str, Vec<u8>, bool); 4] = [
        ("tampered", signed(&tampered_bytes, &v3_sig), true),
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
        Store::new(cache_v2.clone(), &keys)
            .accept_raw_bytes(&v2_bytes, &v2_sig, now_2026_12_21())
            .unwrap();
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
        for (path_label, err) in [
            (
                "newest_known",
                newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
            ),
            (
                "change_index",
                change_index_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
            ),
        ] {
            if expect_bad_sig {
                assert!(
                    matches!(err, LoadError::BadSignature(_)),
                    "{label}/{path_label}: expected BadSignature, got {err:?}"
                );
            } else {
                assert!(
                    matches!(err, LoadError::Malformed(_)),
                    "{label}/{path_label}: expected Malformed, got {err:?}"
                );
            }
        }
        assert_eq!(server.v2_hits(), 0, "{label}: must never fall back to v2");
        assert!(!cache_v3.join(STATE_FILE).exists());
    }
}

#[test]
fn v3_wrong_key_alone_fails_without_v2_fallback_or_cache_masking() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let v3_key = v3_test_key();
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    // Confirm the exact fixture + trusted comment pair is valid under its own key.
    index_v2::verify_and_parse_v3(
        &v3_bytes,
        std::str::from_utf8(&v3_sig).unwrap(),
        &[v3_key.as_str()],
    )
    .unwrap();

    // Seed a valid v2 cache and v2 endpoint signed by REGISTRY_KEYS (a different valid key).
    let (v2_other_bytes, v2_other_sig) = load_fixture("two-ports-index.json");
    Store::new(cache_v2.clone(), REGISTRY_KEYS)
        .accept_raw_bytes(&v2_other_bytes, &v2_other_sig, now_2026_12_21())
        .unwrap();
    let server = DualServer::spawn(
        ("200 OK", signed(&v3_bytes, &v3_sig)),
        ("200 OK", signed(&v2_other_bytes, &v2_other_sig)),
    );
    let slot = LoadedSlot::new();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: REGISTRY_KEYS,
        endpoints: &server.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let refresh_err = newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap_err();
    assert!(
        matches!(refresh_err, LoadError::BadSignature(_)),
        "{refresh_err:?}"
    );
    let change_err = change_index_in(&slot, &ctx, fetch::fetch_raw).unwrap_err();
    assert!(
        matches!(change_err, LoadError::BadSignature(_)),
        "{change_err:?}"
    );
    assert_eq!(server.v2_hits(), 0);
    assert!(!cache_v3.join(STATE_FILE).exists());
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
    let expected = LoadError::Rollback {
        got: 99,
        highest: 100,
    };
    assert_eq!(
        newest_known_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
        expected
    );
    assert_eq!(
        change_index_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
        expected
    );
    assert_eq!(server.v2_hits(), 0);
    assert!(!cache_v3.join(STATE_FILE).exists());
}

#[test]
fn post_latch_v3_rollback_keeps_newer_v3_only_on_newest_known_and_errors_on_change() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_101_bytes, v3_101_sig) = load_fixture_v3("v3-serial-101.json");
    let (v3_100_bytes, v3_100_sig) = load_fixture_v3("v3-serial-100.json");
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");

    let seed_srv = DualServer::spawn(
        ("200 OK", signed(&v3_101_bytes, &v3_101_sig)),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let slot = LoadedSlot::new();
    let seed_ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &seed_srv.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let loaded = newest_known_in(&slot, &seed_ctx, fetch::fetch_raw).unwrap();
    assert_eq!(loaded.index.serial, 101);

    let rollback_srv = DualServer::spawn(
        ("200 OK", signed(&v3_100_bytes, &v3_100_sig)),
        ("200 OK", signed(&v2_bytes, &v2_sig)),
    );
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &rollback_srv.endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let expected = LoadError::Rollback {
        got: 100,
        highest: 101,
    };
    assert_eq!(
        refresh_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
        expected
    );
    assert_eq!(
        change_index_in(&slot, &ctx, fetch::fetch_raw).unwrap_err(),
        expected
    );
    let kept_cold = newest_known_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap();
    assert!(!kept_cold.from_cache);
    assert_eq!(kept_cold.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(kept_cold.index.serial, 101);
    assert_eq!(rollback_srv.v2_hits(), 0);
}

#[test]
fn post_latch_v3_404_and_500_fail_refresh_and_use_v3_cache_only_on_change() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");

    // Seed both v2 and latched v3 caches to prove v2 is never selected post-latch.
    Store::new(cache_v2.clone(), &keys)
        .accept_raw_bytes(&v2_bytes, &v2_sig, now_2026_12_21())
        .unwrap();
    Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_bytes, &v3_sig, now_2026_12_21())
        .unwrap();

    for (status, body) in [
        ("404 Not Found", b"gone".as_slice()),
        ("500 Internal Server Error", b"boom".as_slice()),
    ] {
        let srv = DualServer::spawn(
            (status, body.to_vec()),
            ("200 OK", signed(&v2_bytes, &v2_sig)),
        );
        let ctx = RefreshContext {
            cache_dir_v3: &cache_v3,
            cache_dir_v2: &cache_v2,
            keys: &keys,
            endpoints: &srv.endpoints,
            force_refresh: true,
            now_unix: now_2026_12_21(),
        };
        let refresh_err = refresh_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
        assert!(
            matches!(refresh_err, LoadError::Fetch(_)),
            "{status}: {refresh_err:?}"
        );
        let newest_err = newest_known_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
        assert!(
            matches!(newest_err, LoadError::Fetch(_)),
            "{status}: {newest_err:?}"
        );
        let cached = change_index_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap();
        assert!(cached.from_cache, "{status}");
        assert_eq!(cached.index.schema, index_v2::SCHEMA_V3, "{status}");
        assert_eq!(cached.index.serial, 100, "{status}");
        assert_eq!(srv.v2_hits(), 0, "{status}");
    }

    // Delete v3 snapshot files while keeping registry-v3/state.json and registry-v2/ intact.
    let (snap_idx, snap_sig) = Store::new_v3(cache_v3.clone(), &keys)
        .active_cache_paths()
        .unwrap()
        .unwrap();
    fs::remove_file(snap_idx).unwrap();
    fs::remove_file(snap_sig).unwrap();

    for (status, body) in [
        ("404 Not Found", b"gone".as_slice()),
        ("500 Internal Server Error", b"boom".as_slice()),
    ] {
        let srv = DualServer::spawn(
            (status, body.to_vec()),
            ("200 OK", signed(&v2_bytes, &v2_sig)),
        );
        let ctx = RefreshContext {
            cache_dir_v3: &cache_v3,
            cache_dir_v2: &cache_v2,
            keys: &keys,
            endpoints: &srv.endpoints,
            force_refresh: true,
            now_unix: now_2026_12_21(),
        };
        let err = change_index_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
        assert!(matches!(err, LoadError::Fetch(_)), "{status}: {err:?}");
        assert_eq!(srv.v2_hits(), 0, "{status}");
    }
}

#[test]
fn change_index_in_never_masks_v3_trust_errors_with_seeded_v3_cache() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let (wrong_dom_bytes, wrong_dom_sig) = load_fixture_v3("v3-wrong-domain.json");
    let (v2_as_v3_bytes, v2_as_v3_sig) = load_fixture_v3("v2-signed-as-v3.json");
    let (v3_99_bytes, v3_99_sig) = load_fixture_v3("v3-serial-99.json");
    let mut tampered = v3_bytes.clone();
    tampered[0] ^= 0x01;

    let endpoints = Endpoints::V3 {
        primary: "https://example.org/v3/index.signed".into(),
        fallback_v2: Some("https://example.org/v2/index.signed".into()),
    };
    let slot = LoadedSlot::new();
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    refresh_in(&slot, &ctx, |_| Ok((v3_bytes.clone(), v3_sig.clone()))).unwrap();

    let err = change_index_in(&slot, &ctx, |_| Ok((tampered.clone(), v3_sig.clone()))).unwrap_err();
    assert!(matches!(err, LoadError::BadSignature(_)), "{err:?}");

    let err = change_index_in(&slot, &ctx, |_| {
        Ok((wrong_dom_bytes.clone(), wrong_dom_sig.clone()))
    })
    .unwrap_err();
    assert!(matches!(err, LoadError::BadSignature(_)), "{err:?}");

    let wrong_key_ctx = RefreshContext {
        keys: REGISTRY_KEYS,
        ..ctx
    };
    let err = change_index_in(&slot, &wrong_key_ctx, |_| {
        Ok((v3_bytes.clone(), v3_sig.clone()))
    })
    .unwrap_err();
    assert!(matches!(err, LoadError::BadSignature(_)), "{err:?}");

    let err = change_index_in(&slot, &ctx, |_| {
        Ok((v2_as_v3_bytes.clone(), v2_as_v3_sig.clone()))
    })
    .unwrap_err();
    assert!(matches!(err, LoadError::Malformed(_)), "{err:?}");

    let err = change_index_in(&slot, &ctx, |_| {
        Ok((v3_99_bytes.clone(), v3_99_sig.clone()))
    })
    .unwrap_err();
    assert_eq!(
        err,
        LoadError::Rollback {
            got: 99,
            highest: 100
        }
    );

    let no_keys_ctx = RefreshContext { keys: &[], ..ctx };
    assert_eq!(
        change_index_in(&slot, &no_keys_ctx, |_| {
            Ok((v3_bytes.clone(), v3_sig.clone()))
        })
        .unwrap_err(),
        LoadError::KeyNotConfigured
    );

    fs::write(cache_v3.join(STATE_FILE), b"{not json").unwrap();
    let err = change_index_in(&slot, &ctx, |_| Err(FetchError::Other("500".into()))).unwrap_err();
    assert!(matches!(err, LoadError::CorruptState(_)), "{err:?}");
}

#[test]
fn pre_latch_v3_500_fails_refresh_and_change_while_404_uses_v2_cache() {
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

    // Pre-latch with empty local cache: refresh and change both fail without contacting v2.
    let err = refresh_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    let err = change_index_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert_eq!(srv_500.v2_hits(), 0);

    // Pre-latch with verified v2 cache: 500 still fails both refresh and change without v2 cache.
    Store::new(cache_v2.clone(), &keys)
        .accept_raw_bytes(&v2_bytes, &v2_sig, now_2026_12_21())
        .unwrap();
    let err = refresh_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    let err = newest_known_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    let err = change_index_in(&LoadedSlot::new(), &ctx, fetch::fetch_raw).unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert_eq!(srv_500.v2_hits(), 0);

    // Pre-latch v3 404 with unreachable v2 serves the verified local v2 cache.
    let srv_404 = DualServer::spawn(
        ("404 Not Found", b"not published".to_vec()),
        ("500 Internal Server Error", b"v2 down".to_vec()),
    );
    let ctx_404 = RefreshContext {
        endpoints: &srv_404.endpoints,
        ..ctx
    };
    let cached = change_index_in(&LoadedSlot::new(), &ctx_404, fetch::fetch_raw).unwrap();
    assert!(cached.from_cache);
    assert_eq!(cached.index.schema, index_v2::SCHEMA);
    assert_eq!(cached.index.serial, 100);
    assert_eq!(srv_404.v2_hits(), 1);
}

#[test]
fn concurrent_v3_latch_during_pre_latch_404_fallback_aborts_v2_publication() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let (v3_bytes, v3_sig) = load_fixture_v3("v3-serial-100.json");
    let (v2_bytes, v2_sig) = load_fixture_v3("v2-serial-100.json");
    let endpoints = Endpoints::V3 {
        primary: "https://example.org/v3/index.signed".into(),
        fallback_v2: Some("https://example.org/v2/index.signed".into()),
    };
    let slot = Arc::new(LoadedSlot::new());

    let (v2_entered_tx, v2_entered_rx) = mpsc::channel();
    let (release_v2_tx, release_v2_rx) = mpsc::channel();
    let b_slot = Arc::clone(&slot);
    let b_cache_v3 = cache_v3.clone();
    let b_cache_v2 = cache_v2.clone();
    let b_endpoints = endpoints.clone();
    let b_key = key.clone();
    let b_v2_bytes = v2_bytes.clone();
    let b_v2_sig = v2_sig.clone();
    let thread_b = std::thread::spawn(move || {
        let keys = [b_key.as_str()];
        let ctx = RefreshContext {
            cache_dir_v3: &b_cache_v3,
            cache_dir_v2: &b_cache_v2,
            keys: &keys,
            endpoints: &b_endpoints,
            force_refresh: true,
            now_unix: now_2026_12_21(),
        };
        refresh_in(&b_slot, &ctx, |url| {
            if url.ends_with("/v3/index.signed") {
                Err(FetchError::NotFound("404".into()))
            } else {
                v2_entered_tx.send(()).unwrap();
                release_v2_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("release v2 fallback");
                Ok((b_v2_bytes.clone(), b_v2_sig.clone()))
            }
        })
    });

    v2_entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("thread B entered v2 fallback");

    // Thread A concurrently commits and latches v3 while B's v2 fallback fetch is in flight.
    let keys = [key.as_str()];
    let a_ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let a_cat = refresh_in(&slot, &a_ctx, |_| Ok((v3_bytes.clone(), v3_sig.clone()))).unwrap();
    assert_eq!(a_cat.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(a_cat.index.serial, 100);

    release_v2_tx.send(()).unwrap();
    let b_err = thread_b.join().unwrap().unwrap_err();
    assert!(matches!(b_err, LoadError::Fetch(_)), "{b_err:?}");
    assert_eq!(slot.revision.get(), Some((3, 100)));
    assert!(cache_v3.join(STATE_FILE).exists());
    assert!(!cache_v2.join(STATE_FILE).exists());

    // Simulate a second process calling change_index_in while v3 is latched concurrently.
    let temp2 = tempfile::tempdir().unwrap();
    let cache2_v3 = temp2.path().join(CACHE_DIR_V3);
    let cache2_v2 = temp2.path().join(CACHE_DIR);
    let (c_entered_tx, c_entered_rx) = mpsc::channel();
    let (c_release_tx, c_release_rx) = mpsc::channel();
    let c_cache_v3 = cache2_v3.clone();
    let c_cache_v2 = cache2_v2.clone();
    let c_endpoints = endpoints.clone();
    let c_key = key.clone();
    let thread_c = std::thread::spawn(move || {
        let keys = [c_key.as_str()];
        let ctx = RefreshContext {
            cache_dir_v3: &c_cache_v3,
            cache_dir_v2: &c_cache_v2,
            keys: &keys,
            endpoints: &c_endpoints,
            force_refresh: true,
            now_unix: now_2026_12_21(),
        };
        change_index_in(&LoadedSlot::new(), &ctx, |url| {
            if url.ends_with("/v3/index.signed") {
                Err(FetchError::NotFound("404".into()))
            } else {
                c_entered_tx.send(()).unwrap();
                c_release_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("release change_index v2 fallback");
                Ok((v2_bytes.clone(), v2_sig.clone()))
            }
        })
    });

    c_entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("thread C entered v2 fallback");
    Store::new_v3(cache2_v3.clone(), &keys)
        .accept_raw_bytes(&v3_bytes, &v3_sig, now_2026_12_21())
        .unwrap();
    c_release_tx.send(()).unwrap();

    let c_cat = thread_c.join().unwrap().unwrap();
    assert!(c_cat.from_cache);
    assert_eq!(c_cat.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(c_cat.index.serial, 100);
    assert!(!cache2_v2.join(STATE_FILE).exists());
}

#[test]
fn rollback_recovery_enforces_durable_v3_latch_and_durable_serial_floor() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v2_100_bytes, v2_100_sig) = load_fixture_v3("v2-serial-100.json");
    let (v3_99_bytes, v3_99_sig) = load_fixture_v3("v3-serial-99.json");
    let (v3_100_bytes, v3_100_sig) = load_fixture_v3("v3-serial-100.json");
    let (v3_101_bytes, v3_101_sig) = load_fixture_v3("v3-serial-101.json");
    let endpoints = Endpoints::V3 {
        primary: "https://example.org/v3/index.signed".into(),
        fallback_v2: Some("https://example.org/v2/index.signed".into()),
    };
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };

    // 1. Seed slot in memory with pre-latch v2 serial 100, then latch v3 on disk as another process.
    let slot = LoadedSlot::new();
    let seeded_v2 = refresh_in(&slot, &ctx, |url| {
        if url.ends_with("/v3/index.signed") {
            Err(FetchError::NotFound("404".into()))
        } else {
            Ok((v2_100_bytes.clone(), v2_100_sig.clone()))
        }
    })
    .unwrap();
    assert_eq!(seeded_v2.index.schema, index_v2::SCHEMA);
    assert_eq!(seeded_v2.index.serial, 100);

    Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_100_bytes, &v3_100_sig, now_2026_12_21())
        .unwrap();

    // Even if a v2 rollback raced with a cross-process latch, recovery must never return v2.
    let recovered = recover_rollback(&slot, &ctx, 99, 100, index_v2::SCHEMA).unwrap();
    assert!(!recovered.from_cache);
    assert_eq!(recovered.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(recovered.index.serial, 100);

    // If v3 is latched without a readable v3 snapshot, rollback must error rather than return v2.
    let stale_v2_slot = LoadedSlot::new();
    {
        let mut guard = stale_v2_slot.state.lock().unwrap();
        stale_v2_slot.record(
            &mut guard,
            &endpoints,
            "https://example.org/v2/index.signed",
            &seeded_v2,
        );
    }
    let (snap_idx, snap_sig) = Store::new_v3(cache_v3.clone(), &keys)
        .active_cache_paths()
        .unwrap()
        .unwrap();
    fs::remove_file(snap_idx).unwrap();
    fs::remove_file(snap_sig).unwrap();
    assert_eq!(
        newest_known_in(&stale_v2_slot, &ctx, |_| {
            Ok((v3_99_bytes.clone(), v3_99_sig.clone()))
        })
        .unwrap_err(),
        LoadError::Rollback {
            got: 99,
            highest: 100
        }
    );

    // 2. Remembered v3 serial 100 must be rejected once disk advances to serial 101.
    let v3_slot = LoadedSlot::new();
    Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_100_bytes, &v3_100_sig, now_2026_12_21())
        .unwrap();
    refresh_in(&v3_slot, &ctx, |_| {
        Ok((v3_100_bytes.clone(), v3_100_sig.clone()))
    })
    .unwrap();
    Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_101_bytes, &v3_101_sig, now_2026_12_21())
        .unwrap();

    // Post-latch recovery ignores corrupt or newer v2 state and uses only the v3 floor.
    for v2_state in [r"{not json", r#"{"highest_serial":999}"#] {
        fs::write(cache_v2.join(STATE_FILE), v2_state).unwrap();
        let from_disk = newest_known_in(&v3_slot, &ctx, |_| {
            Ok((v3_99_bytes.clone(), v3_99_sig.clone()))
        })
        .unwrap();
        assert_eq!(from_disk.index.schema, index_v2::SCHEMA_V3);
        assert_eq!(from_disk.index.serial, 101);
    }

    // With state floor raised to 105 and no snapshot >= 105, remembered 101 must be rejected.
    fs::write(cache_v3.join(STATE_FILE), r#"{"highest_serial":105}"#).unwrap();
    assert_eq!(
        newest_known_in(&v3_slot, &ctx, |_| {
            Ok((v3_100_bytes.clone(), v3_100_sig.clone()))
        })
        .unwrap_err(),
        LoadError::Rollback {
            got: 100,
            highest: 105
        }
    );
}

#[test]
fn post_rename_state_flush_failure_preserves_new_v3_snapshot_for_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let cache_v3 = temp.path().join(CACHE_DIR_V3);
    let cache_v2 = temp.path().join(CACHE_DIR);
    let key = v3_test_key();
    let keys = [key.as_str()];
    let (v3_100_bytes, v3_100_sig) = load_fixture_v3("v3-serial-100.json");
    let (v3_101_bytes, v3_101_sig) = load_fixture_v3("v3-serial-101.json");

    // Simulate a flush error after state.json has already been atomically renamed into place.
    crate::profile_txn::durable::fail_next_replace_flush(&cache_v3.join(STATE_FILE));
    let err = Store::new_v3(cache_v3.clone(), &keys)
        .accept_raw_bytes(&v3_100_bytes, &v3_100_sig, now_2026_12_21())
        .unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert!(cache_v3.join(STATE_FILE).exists());

    // The newly latched snapshot files must still exist and verify cleanly on recovery.
    let mut reopened = Store::new_v3(cache_v3.clone(), &keys);
    let (snap_idx, snap_sig) = reopened.active_cache_paths().unwrap().unwrap();
    assert!(snap_idx.exists(), "missing {}", snap_idx.display());
    assert!(snap_sig.exists(), "missing {}", snap_sig.display());
    let recovered = reopened.load_cached(now_2026_12_21()).unwrap();
    assert!(recovered.from_cache);
    assert_eq!(recovered.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(recovered.index.serial, 100);

    // Offline mutation path also recovers the latched v3 snapshot cleanly.
    let endpoints = Endpoints::V3 {
        primary: "https://example.org/v3/index.signed".into(),
        fallback_v2: Some("https://example.org/v2/index.signed".into()),
    };
    let ctx = RefreshContext {
        cache_dir_v3: &cache_v3,
        cache_dir_v2: &cache_v2,
        keys: &keys,
        endpoints: &endpoints,
        force_refresh: true,
        now_unix: now_2026_12_21(),
    };
    let offline = change_index_in(&LoadedSlot::new(), &ctx, |_| {
        Err(FetchError::Other("500".into()))
    })
    .unwrap();
    assert!(offline.from_cache);
    assert_eq!(offline.index.schema, index_v2::SCHEMA_V3);
    assert_eq!(offline.index.serial, 100);

    // Updating from 100 -> 101 with a post-rename flush error keeps both snapshots and loads 101.
    crate::profile_txn::durable::fail_next_replace_flush(&cache_v3.join(STATE_FILE));
    let err = reopened
        .accept_raw_bytes(&v3_101_bytes, &v3_101_sig, now_2026_12_21())
        .unwrap_err();
    assert!(matches!(err, LoadError::Fetch(_)), "{err:?}");
    assert!(snap_idx.exists());
    assert!(snap_sig.exists());
    let recovered_101 = Store::new_v3(cache_v3.clone(), &keys)
        .load_cached(now_2026_12_21())
        .unwrap();
    assert_eq!(recovered_101.index.serial, 101);

    // Next v3 commit sweeps orphan snapshot files left by the interrupted update.
    reopened
        .accept_raw_bytes(&v3_101_bytes, &v3_101_sig, now_2026_12_21())
        .unwrap();
    assert!(!snap_idx.exists() && !snap_sig.exists());
    assert_eq!(fs::read_dir(&cache_v3).unwrap().count(), 3);
}
