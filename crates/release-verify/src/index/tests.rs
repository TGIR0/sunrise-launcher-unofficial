use super::*;
use crate::{SigningKey, launcher_message, parse_keys, sums_file, trusted_keys, verify_launcher};
use serde_json::{Value, json};

const SAMPLE: &[u8] = include_bytes!("../../tests/release-index/release-index.json");
const SAMPLE_SIGNATURE: &[u8] = include_bytes!("../../tests/release-index/release-index.json.sig");
const SAMPLE_KEY: &str = include_str!("../../tests/release-index/test.pub");
const SAMPLE_SERIAL: u64 = 1_798_026_322;

fn sample_keys() -> Vec<PublicKey> {
    parse_keys(SAMPLE_KEY).unwrap()
}

fn new_key() -> (SigningKey, Vec<PublicKey>) {
    let (key, _) = SigningKey::generate().unwrap();
    let public = vec![key.public()];
    (key, public)
}

/// The sample after `edit`, signed by a new key and verified with it.
fn verify_edited(edit: impl FnOnce(&mut Value)) -> Result<ReleaseIndex, IndexError> {
    let mut document: Value = serde_json::from_slice(SAMPLE).unwrap();
    edit(&mut document);
    let json = serde_json::to_vec(&document).unwrap();
    let (key, keys) = new_key();
    verify(&json, key.sign_index(&json).as_bytes(), &keys, None)
}

#[test]
fn the_published_sample_verifies_with_its_own_key_only() {
    let index = verify(SAMPLE, SAMPLE_SIGNATURE, &sample_keys(), None).unwrap();
    assert_eq!(index.serial, SAMPLE_SERIAL);
    assert_eq!(index.generated, "2026-12-23T11:45:22Z");
    let line = &index.lines[0];
    assert_eq!(line.game, "26.3");
    assert_eq!(line.stable.latest, None);
    assert_eq!(line.nightly.latest.as_deref(), Some("nightly"));
    let nightly = &line.nightly.builds[0];
    assert_eq!(nightly.build, "nightly-2026-11-20-9425651");
    assert_eq!(nightly.release.as_ref().unwrap().protocol, 777);
    assert_eq!(nightly.assets["sunrise-linux-x86_64.tar.gz"], 83_427_587);
    let (dev, sdk) = (&line.dev.builds[0], &index.sdks[0]);
    assert_eq!(dev.commit, sdk.commit);
    assert_eq!(dev.sdk.as_deref(), Some(sdk.index.as_str()));
    assert!(sdk.targets["x86_64-unknown-linux-gnu"].contains(&"runtime".to_string()));
    let launcher = &index.launcher.releases[0];
    assert_eq!(launcher.mirror.as_ref().unwrap().tag, "v1.5.0");

    let refused = |keys: &[PublicKey]| verify(SAMPLE, SAMPLE_SIGNATURE, keys, None).unwrap_err();
    assert!(!trusted_keys().is_empty());
    assert_eq!(refused(&trusted_keys()), IndexError::BadSignature);
    assert_eq!(refused(&[]), IndexError::NoKeys);
}

#[test]
fn one_changed_byte_is_refused() {
    let mut json = SAMPLE.to_vec();
    let digit = json.iter().rposition(u8::is_ascii_digit).unwrap();
    json[digit] ^= 1;
    assert!(serde_json::from_slice::<Value>(&json).is_ok());
    assert_eq!(
        verify(&json, SAMPLE_SIGNATURE, &sample_keys(), None),
        Err(IndexError::BadSignature)
    );
}

#[test]
fn another_kind_of_release_signature_never_passes_for_an_index() {
    let (key, keys) = new_key();
    let sdk = format!("sdk-{}", "ab".repeat(20));
    for signature in [
        key.sign("nightly-26.4", SAMPLE),
        key.sign(TAG, SAMPLE),
        key.sign(&sdk, SAMPLE),
        key.sign_bytes(&launcher_message("v1.5.0", SAMPLE)),
        key.sign_bytes(SAMPLE),
    ] {
        assert_eq!(
            verify(SAMPLE, signature.as_bytes(), &keys, None),
            Err(IndexError::BadSignature)
        );
    }
    assert!(verify(SAMPLE, key.sign_index(SAMPLE).as_bytes(), &keys, None).is_ok());
}

#[test]
fn an_index_signature_never_passes_for_a_release() {
    let (key, keys) = new_key();
    let list = sums_file(&[("game.tar.gz".into(), "ab".repeat(32))]);
    let sums = list.as_bytes();
    let index = key.sign_index(sums);
    for tag in [TAG, "nightly-26.4", "sdk-abc"] {
        assert!(crate::verify(tag, sums, &key.sign(tag, sums), &keys).is_ok());
        assert!(crate::verify(tag, sums, &index, &keys).is_err(), "{tag}");
    }
    let launcher = key.sign_bytes(&launcher_message("v1.5.0", sums));
    assert!(verify_launcher("v1.5.0", sums, &launcher, &keys).is_ok());
    assert!(verify_launcher("v1.5.0", sums, &index, &keys).is_err());
}

#[test]
fn one_good_line_is_enough_among_junk_and_foreign_ones() {
    let (key, keys) = new_key();
    let (foreign, _) = new_key();
    let good = key.sign_index(SAMPLE);
    let unpadded = good.trim_end_matches('=');
    let mut file = b"\xff\xfe not text\n\nnot base64!\nAAAA\n".to_vec();
    file.extend_from_slice(format!("{}\n", foreign.sign_index(SAMPLE)).as_bytes());
    file.extend_from_slice(format!("{}\n", key.sign_index(b"the previous index")).as_bytes());
    file.extend_from_slice(format!("{unpadded}\n").as_bytes());
    assert_eq!(
        verify(SAMPLE, &file, &keys, None),
        Err(IndexError::BadSignature)
    );
    file.extend_from_slice(format!("{good}\n").as_bytes());
    assert!(verify(SAMPLE, &file, &keys, None).is_ok());
}

#[test]
fn files_up_to_the_exact_limits_are_accepted_and_no_larger() {
    let (key, keys) = new_key();
    let mut json = SAMPLE.to_vec();
    json.resize(MAX_INDEX_BYTES, b' ');
    let mut signature = key.sign_index(&json).into_bytes();
    signature.resize(MAX_SIGNATURE_BYTES, b'\n');
    assert!(verify(&json, &signature, &keys, None).is_ok());

    signature.push(b'\n');
    assert_eq!(
        verify(&json, &signature, &keys, None),
        Err(IndexError::TooLarge {
            file: SIGNATURE_FILE,
            limit: MAX_SIGNATURE_BYTES
        })
    );
    json.push(b' ');
    let signature = key.sign_index(&json);
    assert_eq!(
        verify(&json, signature.as_bytes(), &keys, None),
        Err(IndexError::TooLarge {
            file: FILE,
            limit: MAX_INDEX_BYTES
        })
    );
}

#[test]
fn another_kind_repository_or_schema_is_named() {
    assert_eq!(
        verify_edited(|d| d["kind"] = json!("mod-index")),
        Err(IndexError::WrongKind("mod-index".into()))
    );
    assert_eq!(
        verify_edited(|d| d["repository"] = json!("arismoko/horizon")),
        Err(IndexError::WrongRepository("arismoko/horizon".into()))
    );
    let newer = |d: &mut Value| {
        *d = json!({"kind": KIND, "repository": REPOSITORY, "schema": 2, "serial": "x", "lines": {}});
    };
    assert_eq!(verify_edited(newer), Err(IndexError::UnsupportedSchema(2)));
}

#[test]
fn a_lower_serial_is_a_rollback_and_an_equal_or_higher_one_is_not() {
    let after = |accepted| verify(SAMPLE, SAMPLE_SIGNATURE, &sample_keys(), Some(accepted));
    assert_eq!(
        after(SAMPLE_SERIAL + 1),
        Err(IndexError::Rollback {
            serial: SAMPLE_SERIAL,
            accepted: SAMPLE_SERIAL + 1
        })
    );
    assert!(after(SAMPLE_SERIAL).is_ok());
    assert!(after(SAMPLE_SERIAL - 1).is_ok());
}

#[test]
fn unknown_fields_are_ignored_and_nullable_ones_can_be_null() {
    let index = verify_edited(|d| {
        d["added"] = json!({"later": true});
        d["launcher"]["latest"] = Value::Null;
        d["launcher"]["releases"][0]["mirror"] = Value::Null;
        let build = &mut d["lines"][0]["nightly"]["builds"][0];
        build["added"] = json!(1);
        build["release"] = Value::Null;
        build["sdk"] = Value::Null;
        d["withheld"] = json!([{"tag": "sdk-x", "reason": "asset-mismatch"}]);
    })
    .unwrap();
    let build = &index.lines[0].nightly.builds[0];
    assert_eq!((&build.release, &build.sdk), (&None, &None));
    assert_eq!(index.launcher.latest, None);
    assert_eq!(index.launcher.releases[0].mirror, None);
    assert_eq!(index.withheld[0].reason, "asset-mismatch");
}

#[test]
fn a_signed_file_of_another_shape_is_malformed() {
    let (key, keys) = new_key();
    for json in [&b"not json"[..], b"[]", b"{}"] {
        let result = verify(json, key.sign_index(json).as_bytes(), &keys, None);
        assert!(matches!(result, Err(IndexError::Malformed(_))));
    }
    let result = verify_edited(|d| d["lines"] = json!({}));
    assert!(matches!(result, Err(IndexError::Malformed(_))));
}

#[test]
fn a_commit_or_digest_that_is_not_full_lowercase_hex_is_refused() {
    let build = "/lines/0/nightly/builds/0";
    for (field, length) in [
        (format!("{build}/commit"), 40),
        (format!("{build}/sums"), 64),
        (format!("{build}/sdk"), 64),
        ("/lines/0/dev/builds/0/sums".into(), 64),
        ("/sdks/0/commit".into(), 40),
        ("/sdks/0/sums".into(), 64),
        ("/sdks/0/index".into(), 64),
        ("/launcher/releases/0/sums".into(), 64),
    ] {
        let with = |value: String| {
            verify_edited(|d| *d.pointer_mut(&field).unwrap() = Value::String(value))
        };
        assert!(with("a".repeat(length)).is_ok(), "{field}");
        for bad in [
            "a".repeat(length - 1),
            "a".repeat(length + 1),
            "A".repeat(length),
            "g".repeat(length),
        ] {
            let refused = matches!(with(bad.clone()), Err(IndexError::Malformed(_)));
            assert!(refused, "{field}: {bad}");
        }
    }
}
