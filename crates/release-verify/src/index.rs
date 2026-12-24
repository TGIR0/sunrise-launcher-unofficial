//! Sunrise's signed release index: one file that lists every build, SDK and launcher release, for discovery only.
//!
//! A release found here is still checked by its own `SHA256SUMS` signature before an install.
use crate::{PublicKey, REPOSITORY, any_line_signs};
use serde::Deserialize;
use std::collections::BTreeMap;

/// The GitHub release that carries the index.
pub const TAG: &str = "release-index";
/// The index's asset name.
pub const FILE: &str = "release-index.json";
/// Its signatures' asset name.
pub const SIGNATURE_FILE: &str = "release-index.json.sig";
/// The largest index accepted.
pub const MAX_INDEX_BYTES: usize = 262_144;
/// The largest signature file accepted.
pub const MAX_SIGNATURE_BYTES: usize = 4_096;

const KIND: &str = "sunrise-release-index";
const SCHEMA: u64 = 1;
const COMMIT_HEX: usize = 40;
const SHA256_HEX: usize = 64;

/// What an index signature covers: its own prefix, so no other kind of release signature passes for it, then the exact file.
pub fn message(json: &[u8]) -> Vec<u8> {
    [b"sunrise release-index v1\n", json].concat()
}

/// Why an index was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    TooLarge {
        file: &'static str,
        limit: usize,
    },
    NoKeys,
    BadSignature,
    Malformed(String),
    WrongKind(String),
    WrongRepository(String),
    /// Written for a newer launcher.
    UnsupportedSchema(u64),
    /// Older than an index already accepted.
    Rollback {
        serial: u64,
        accepted: u64,
    },
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { file, limit } => write!(f, "{file} is larger than {limit} bytes"),
            Self::NoKeys => write!(f, "no release key is built in to check {FILE} with"),
            Self::BadSignature => write!(f, "{FILE} is not signed by a trusted release key"),
            Self::Malformed(detail) => write!(f, "{FILE} is malformed: {detail}"),
            Self::WrongKind(kind) => write!(f, "{FILE} has kind {kind:?}, not {KIND:?}"),
            Self::WrongRepository(repository) => {
                write!(f, "{FILE} is for {repository:?}, not {REPOSITORY:?}")
            }
            Self::UnsupportedSchema(schema) => write!(
                f,
                "{FILE} has schema {schema}, but this launcher reads schema {SCHEMA}: update the launcher"
            ),
            Self::Rollback { serial, accepted } => write!(
                f,
                "{FILE} has serial {serial}, older than the accepted {accepted}"
            ),
        }
    }
}

impl std::error::Error for IndexError {}

/// The whole index.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseIndex {
    /// Strictly increasing from one published index to the next.
    pub serial: u64,
    /// When its content last changed (RFC 3339).
    pub generated: String,
    /// Minecraft lines, newest first.
    pub lines: Vec<Line>,
    /// Lines left out by retention.
    pub older_lines: u64,
    /// Newest published first.
    pub sdks: Vec<Sdk>,
    pub older_sdks: u64,
    pub launcher: Launcher,
    /// Public releases that can't be offered.
    pub withheld: Vec<Withheld>,
    pub withheld_more: u64,
}

/// One Minecraft version's builds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Line {
    pub game: String,
    pub stable: Builds,
    pub nightly: Builds,
    pub dev: Builds,
}

/// One channel's builds, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Builds {
    /// The first build's tag.
    pub latest: Option<String>,
    pub older: u64,
    pub builds: Vec<Build>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Build {
    /// GitHub's release id.
    pub id: u64,
    /// The GitHub tag, which can be a rolling one (`nightly-26.4`).
    pub tag: String,
    /// The build ID; for a Stable, its tag.
    pub build: String,
    pub title: String,
    /// The full commit.
    pub commit: String,
    pub published: String,
    /// SHA-256 of the release's `SHA256SUMS`.
    pub sums: String,
    /// None for a build signed before `sunrise-release.json` existed.
    pub release: Option<ReleaseFacts>,
    /// SHA-256 of the release's `sdk.json`; None when it carries none.
    pub sdk: Option<String>,
    /// Exactly the files `SHA256SUMS` lists, and their sizes.
    pub assets: BTreeMap<String, u64>,
}

/// What a build's signed `sunrise-release.json` says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseFacts {
    pub contract: u32,
    pub launcher_min: String,
    pub protocol: u32,
}

/// The mod SDK release `sdk-<commit>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Sdk {
    pub id: u64,
    pub commit: String,
    pub game: String,
    /// The commit's UTC date, never a release date.
    pub date: String,
    pub published: String,
    pub sums: String,
    /// SHA-256 of its `sdk.json`.
    pub index: String,
    pub package_format: u32,
    pub content_api: String,
    pub rust: String,
    /// The archive kinds of each target.
    pub targets: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Launcher {
    /// A version, not a tag.
    pub latest: Option<String>,
    pub older: u64,
    pub releases: Vec<LauncherRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LauncherRelease {
    pub id: u64,
    pub version: String,
    /// Its tag in [`REPOSITORY`].
    pub tag: String,
    /// The same release in the launcher's own repository.
    pub mirror: Option<Mirror>,
    pub published: String,
    pub sums: String,
    pub assets: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Mirror {
    pub repository: String,
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Withheld {
    pub tag: String,
    pub reason: String,
}

/// The index in `json` if one of `keys` signed it and its serial is not below `accepted`, the highest accepted before.
pub fn verify(
    json: &[u8],
    signature: &[u8],
    keys: &[PublicKey],
    accepted: Option<u64>,
) -> Result<ReleaseIndex, IndexError> {
    check_size(FILE, json, MAX_INDEX_BYTES)?;
    check_size(SIGNATURE_FILE, signature, MAX_SIGNATURE_BYTES)?;
    if keys.is_empty() {
        return Err(IndexError::NoKeys);
    }
    if !any_line_signs(&message(json), signature, keys) {
        return Err(IndexError::BadSignature);
    }
    check_envelope(json)?;
    let index: ReleaseIndex = serde_json::from_slice(json).map_err(malformed)?;
    check_digests(&index)?;
    match accepted {
        Some(accepted) if index.serial < accepted => Err(IndexError::Rollback {
            serial: index.serial,
            accepted,
        }),
        _ => Ok(index),
    }
}

fn check_size(file: &'static str, bytes: &[u8], limit: usize) -> Result<(), IndexError> {
    if bytes.len() > limit {
        return Err(IndexError::TooLarge { file, limit });
    }
    Ok(())
}

fn malformed(error: serde_json::Error) -> IndexError {
    IndexError::Malformed(error.to_string())
}

/// Checks what the file is before its shape: another schema's may differ in everything else.
fn check_envelope(json: &[u8]) -> Result<(), IndexError> {
    let document: serde_json::Value = serde_json::from_slice(json).map_err(malformed)?;
    let text = |field: &str| {
        document[field]
            .as_str()
            .ok_or_else(|| IndexError::Malformed(format!("{field} is not a string")))
    };
    let kind = text("kind")?;
    if kind != KIND {
        return Err(IndexError::WrongKind(kind.to_string()));
    }
    let repository = text("repository")?;
    if repository != REPOSITORY {
        return Err(IndexError::WrongRepository(repository.to_string()));
    }
    match document["schema"].as_u64() {
        Some(SCHEMA) => Ok(()),
        Some(schema) => Err(IndexError::UnsupportedSchema(schema)),
        None => Err(IndexError::Malformed("schema is not a number".into())),
    }
}

fn check_digests(index: &ReleaseIndex) -> Result<(), IndexError> {
    let builds = index
        .lines
        .iter()
        .flat_map(|line| [&line.stable, &line.nightly, &line.dev])
        .flat_map(|channel| &channel.builds);
    for build in builds {
        check_hex(&build.tag, "commit", &build.commit, COMMIT_HEX)?;
        check_hex(&build.tag, "sums", &build.sums, SHA256_HEX)?;
        if let Some(sdk) = &build.sdk {
            check_hex(&build.tag, "sdk", sdk, SHA256_HEX)?;
        }
    }
    for sdk in &index.sdks {
        check_hex("an SDK", "commit", &sdk.commit, COMMIT_HEX)?;
        check_hex(&sdk.commit, "sums", &sdk.sums, SHA256_HEX)?;
        check_hex(&sdk.commit, "index", &sdk.index, SHA256_HEX)?;
    }
    for release in &index.launcher.releases {
        check_hex(&release.tag, "sums", &release.sums, SHA256_HEX)?;
    }
    Ok(())
}

fn check_hex(entry: &str, field: &str, value: &str, length: usize) -> Result<(), IndexError> {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if value.len() == length && value.bytes().all(hex) {
        return Ok(());
    }
    Err(IndexError::Malformed(format!(
        "{entry}: {field} {value:?} is not {length} lowercase hex digits"
    )))
}

#[cfg(any(test, feature = "signing"))]
impl crate::SigningKey {
    /// A signature line for [`SIGNATURE_FILE`].
    pub fn sign_index(&self, json: &[u8]) -> String {
        self.sign_bytes(&message(json))
    }
}

#[cfg(test)]
mod tests;
