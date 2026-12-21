//! Verification and validation tests for the v3 multi-line mod registry index contract.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use sunrise_launcher_smod::index_v2::{
    self, Build, Index, LEGACY_GAME_LINE, SCHEMA, SCHEMA_V3, VerifyError, build_game_line,
    is_game_version, valid_build_id_v2, valid_build_id_v3, verify_and_parse, verify_and_parse_v3,
    verify_signature, verify_signature_v3,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/index_v3")
}

fn test_public_key() -> String {
    std::fs::read_to_string(fixtures().join("test.pub"))
        .unwrap()
        .trim()
        .to_owned()
}

fn load_fixture(name: &str) -> (Vec<u8>, String) {
    let bytes = std::fs::read(fixtures().join(name)).unwrap();
    let sig = std::fs::read_to_string(fixtures().join(format!("{name}.minisig"))).unwrap();
    (bytes, sig)
}

fn v3_json() -> Value {
    let bytes = std::fs::read(fixtures().join("v3-serial-100.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn v2_json() -> Value {
    let bytes = std::fs::read(fixtures().join("v2-serial-100.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn signed_v3_contract_vectors_match_expected_v3_and_v2_outcomes() {
    let key = test_public_key();
    let keys = [key.as_str()];

    for (name, expected_serial) in [
        ("v3-serial-100.json", 100u64),
        ("v3-serial-101.json", 101u64),
        ("v3-serial-99.json", 99u64),
    ] {
        let (bytes, sig) = load_fixture(name);
        let index = verify_and_parse_v3(&bytes, &sig, &keys).unwrap();
        assert_eq!(index.schema, SCHEMA_V3);
        assert_eq!(index.serial, expected_serial);
        assert_eq!(index.builds.len(), 11);
        assert_eq!(
            index
                .build("nightly-2026-12-20-0c02067")
                .unwrap()
                .game_line(),
            Some("26.3")
        );
        assert_eq!(
            index
                .build("nightly-26.4-2026-12-20-1a2b3c4")
                .unwrap()
                .game_line(),
            Some("26.4")
        );
        assert_eq!(
            index
                .build("dev-26.4.1-2026-12-20-2b3c4d5")
                .unwrap()
                .game_line(),
            Some("26.4.1")
        );

        let v2_err = verify_and_parse(&bytes, &sig, &keys).unwrap_err();
        assert!(
            matches!(v2_err, VerifyError::BadSignature(_)),
            "{name} must be rejected by v2 as BadSignature, got {v2_err:?}"
        );
        assert!(matches!(
            verify_signature(&bytes, &sig, &keys),
            Err(VerifyError::BadSignature(_))
        ));
    }

    // Valid v2 fixture passes v2 and is rejected by v3 as BadSignature (domain separation).
    let (v2_bytes, v2_sig) = load_fixture("v2-serial-100.json");
    let v2_index = verify_and_parse(&v2_bytes, &v2_sig, &keys).unwrap();
    assert_eq!(v2_index.schema, SCHEMA);
    assert_eq!(v2_index.serial, 100);
    assert!(matches!(
        verify_and_parse_v3(&v2_bytes, &v2_sig, &keys),
        Err(VerifyError::BadSignature(_))
    ));
    assert!(matches!(
        verify_signature_v3(&v2_bytes, &v2_sig, &keys),
        Err(VerifyError::BadSignature(_))
    ));

    // v3 payload signed with v2 trusted comment: v3 rejects BadSignature, v2 rejects Malformed.
    let (wrong_dom_bytes, wrong_dom_sig) = load_fixture("v3-wrong-domain.json");
    assert!(matches!(
        verify_and_parse_v3(&wrong_dom_bytes, &wrong_dom_sig, &keys),
        Err(VerifyError::BadSignature(_))
    ));
    assert!(matches!(
        verify_and_parse(&wrong_dom_bytes, &wrong_dom_sig, &keys),
        Err(VerifyError::Malformed(_))
    ));

    // v2 payload signed with v3 trusted comment: v3 rejects Malformed, v2 rejects BadSignature.
    let (v2_as_v3_bytes, v2_as_v3_sig) = load_fixture("v2-signed-as-v3.json");
    assert!(matches!(
        verify_and_parse_v3(&v2_as_v3_bytes, &v2_as_v3_sig, &keys),
        Err(VerifyError::Malformed(_))
    ));
    assert!(matches!(
        verify_and_parse(&v2_as_v3_bytes, &v2_as_v3_sig, &keys),
        Err(VerifyError::BadSignature(_))
    ));
}

#[test]
fn v3_signature_verification_fails_closed_on_empty_keys_wrong_key_and_tampered_bytes() {
    let key = test_public_key();
    let (bytes, sig) = load_fixture("v3-serial-100.json");

    assert_eq!(
        verify_and_parse_v3(&bytes, &sig, &[]),
        Err(VerifyError::KeyNotConfigured)
    );
    assert_eq!(
        verify_signature_v3(&bytes, &sig, &["   "]),
        Err(VerifyError::KeyNotConfigured)
    );

    let v2_other_key = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/index_v2/test.pub"),
    )
    .unwrap();
    assert!(matches!(
        verify_and_parse_v3(&bytes, &sig, &[v2_other_key.trim()]),
        Err(VerifyError::BadSignature(_))
    ));

    let mut tampered = bytes;
    tampered[0] ^= 0x01;
    assert!(matches!(
        verify_and_parse_v3(&tampered, &sig, &[key.as_str()]),
        Err(VerifyError::BadSignature(_))
    ));
}

#[test]
fn canonical_mc_grammar_and_build_id_validators_enforce_v2_and_v3_rules() {
    for valid in ["26.3", "26.4", "26.4.1", "26.0", "26.4.0", "1.21.4", "0.1"] {
        assert!(is_game_version(valid), "expected valid mc {valid:?}");
    }
    for invalid in [
        "", "26", "026.3", "26.04", "26.4.01", "26.00", "26.4.1.2", "26.3-rc1", "v26.3", "26..3",
        ".26.3", "26.3.", "../26.4",
    ] {
        assert!(!is_game_version(invalid), "expected invalid mc {invalid:?}");
    }

    assert_eq!(build_game_line("26.3-0.1.0"), Some("26.3"));
    assert_eq!(build_game_line("26.4-0.1.0"), Some("26.4"));
    assert_eq!(build_game_line("26.4.1-0.1.0"), Some("26.4.1"));
    assert_eq!(
        build_game_line("nightly-2026-12-20-0c02067"),
        Some(LEGACY_GAME_LINE)
    );
    assert_eq!(
        build_game_line("dev-2026-12-20-0c02067"),
        Some(LEGACY_GAME_LINE)
    );
    assert_eq!(
        build_game_line("nightly-26.3-2026-12-20-0c02067"),
        Some("26.3")
    );
    assert_eq!(
        build_game_line("nightly-26.4-2026-12-20-1a2b3c4"),
        Some("26.4")
    );
    assert_eq!(
        build_game_line("dev-26.4.1-2026-12-20-2b3c4d5"),
        Some("26.4.1")
    );

    // Versioned Nightly/Dev IDs pass v3 and fail v2.
    for versioned in [
        "nightly-26.3-2026-12-20-0c02067",
        "nightly-26.4-2026-12-20-1a2b3c4",
        "dev-26.4-2026-12-20-1a2b3c4",
        "dev-26.4.1-2026-12-20-2b3c4d5",
    ] {
        assert!(valid_build_id_v3(versioned), "{versioned}");
        assert!(!valid_build_id_v2(versioned), "{versioned}");
        assert!(!index_v2::valid_build_id(versioned), "{versioned}");
    }

    for invalid in [
        "nightly-026.4-2026-12-20-1a2b3c4",
        "dev-26.04-2026-12-20-1a2b3c4",
        "nightly-26.4.01-2026-12-20-1a2b3c4",
        "nightly-26.4.1.2-2026-12-20-1a2b3c4",
        "26.4.1.2-0.1.0",
        "026.4-0.1.0",
        "nightly-26.4",
        "dev-26.4",
        "nightly-26.4-2026-12-20-ABCDEF0",
        "nightly-26.4-2026-12-20-1a2b3c",
    ] {
        assert_eq!(build_game_line(invalid), None, "{invalid}");
        assert!(!valid_build_id_v3(invalid), "{invalid}");
        assert!(!valid_build_id_v2(invalid), "{invalid}");
    }

    // Build::game_line prefers explicit game and falls back to build_game_line(&id).
    let legacy = Build {
        id: "nightly-2026-12-20-0c02067".into(),
        commit: "0c02067000000000000000000000000000000001".into(),
        game: None,
    };
    assert_eq!(legacy.game_line(), Some("26.3"));
    let versioned = Build {
        id: "nightly-26.4-2026-12-20-1a2b3c4".into(),
        commit: "1a2b3c4000000000000000000000000000000002".into(),
        game: Some("26.4".into()),
    };
    assert_eq!(versioned.game_line(), Some("26.4"));
}

#[test]
fn v3_check_rejects_missing_or_mismatched_build_game_and_bad_build_ids() {
    // Missing Build.game in v3.
    let mut missing_game = v3_json();
    missing_game["builds"][0]
        .as_object_mut()
        .unwrap()
        .remove("game");
    assert!(Index::parse_v3(&missing_game.to_string()).is_err());

    // Mismatched Build.game vs versioned Build.id.
    let mut mismatch_versioned = v3_json();
    mismatch_versioned["builds"][6]["game"] = json!("26.3");
    assert!(Index::parse_v3(&mismatch_versioned.to_string()).is_err());

    // Mismatched Build.game vs legacy Build.id.
    let mut mismatch_legacy = v3_json();
    mismatch_legacy["builds"][1]["game"] = json!("26.4");
    assert!(Index::parse_v3(&mismatch_legacy.to_string()).is_err());

    // Mismatched Build.game vs stable Build.id.
    let mut mismatch_stable = v3_json();
    mismatch_stable["builds"][5]["game"] = json!("26.3");
    assert!(Index::parse_v3(&mismatch_stable.to_string()).is_err());

    // Leading-zero or 4-part MC in Build.game or Build.id.
    for bad_game in ["026.4", "26.04", "26.4.01", "26.4.1.2"] {
        let mut bad = v3_json();
        bad["builds"][5]["game"] = json!(bad_game);
        assert!(Index::parse_v3(&bad.to_string()).is_err());
    }

    // Commit prefix mismatch on versioned Nightly build.
    let mut bad_commit = v3_json();
    bad_commit["builds"][6]["commit"] = json!("ffffffffffffffffffffffffffffffffffffffff");
    assert!(Index::parse_v3(&bad_commit.to_string()).is_err());

    // Schema mismatch: schema 2 fails parse_v3, schema 3 fails parse (v2).
    assert!(Index::parse_v3(&v2_json().to_string()).is_err());
    assert!(Index::parse(&v3_json().to_string()).is_err());
}

#[test]
fn v2_strictly_rejects_versioned_nightly_and_dev_build_ids_everywhere() {
    let versioned = "nightly-26.4-2026-12-20-1a2b3c4";

    let mut in_builds = v2_json();
    in_builds["builds"].as_array_mut().unwrap().push(json!({
        "id": versioned,
        "commit": "1a2b3c4000000000000000000000000000000002"
    }));
    assert!(Index::parse(&in_builds.to_string()).is_err());

    let mut in_sunrise = v2_json();
    in_sunrise["projects"][0]["releases"][0]["sunrise"] = json!(versioned);
    assert!(Index::parse(&in_sunrise.to_string()).is_err());

    let mut in_fits = v2_json();
    in_fits["projects"][0]["releases"][0]["fits"] = json!([versioned]);
    assert!(Index::parse(&in_fits.to_string()).is_err());

    let mut in_dnf = v2_json();
    in_dnf["projects"][0]["releases"][0]["does_not_fit"] = json!([versioned]);
    assert!(Index::parse(&in_dnf.to_string()).is_err());

    let mut in_dep_unavail = v2_json();
    in_dep_unavail["projects"][0]["releases"][0]["dependency_unavailable"] = json!([
        { "build": versioned, "mod": "map_markers" }
    ]);
    assert!(Index::parse(&in_dep_unavail.to_string()).is_err());
}
