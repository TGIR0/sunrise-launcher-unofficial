//! Signed v2 and v3 mod registry catalogues (`v2/index.signed` and `v3/index.signed`).
//!
//! Readers verify the minisign signature over the exact bytes of `index.json` before parsing.
//! Both schemas ignore unknown fields for forward compatibility and refuse any malformed payload
//! whole without salvaging partial entries.
use serde::{Deserialize, Serialize};
use std::fmt;

pub use crate::index::Kind;
use crate::manifest::JarRef;
pub use crate::manifest::valid_mod_id;

mod validate;

pub use validate::{
    build_game_line, is_game_version, parse_rfc3339_utc, valid_build_id, valid_build_id_v2,
    valid_build_id_v3, valid_project_id, valid_slug,
};

/// The schema-2 version number accepted by legacy readers.
pub const SCHEMA: u32 = 2;

/// The schema-3 version number carrying multi-line Minecraft game versions and versioned builds.
pub const SCHEMA_V3: u32 = 3;

/// Exact minisign trusted comment required on every `v3/index.signed` signature (and forbidden on v2).
pub const TRUSTED_COMMENT_V3: &str = "Sunrise mod registry v3";

/// Minecraft game line implied by legacy unversioned Nightly/Dev build IDs.
pub const LEGACY_GAME_LINE: &str = "26.3";

/// Maximum size of a fetched registry index in bytes (same bound as v1).
pub const MAX_INDEX: u64 = 16 << 20;

/// Maximum size of a fetched minisign `.minisig` signature file in bytes.
pub const MAX_SIGNATURE: u64 = 16 << 10;

/// Age after which an accepted index's `generated` timestamp produces a non-blocking warning
/// (7 days). `generated` is informational only and never expires or rejects an index.
pub const STALE_AFTER_SECS: i64 = 7 * 24 * 60 * 60;

/// Maximum number of categories a project page may declare (Modrinth `tags.rs:10`).
const MAX_PROJECT_CATEGORIES: usize = 8;

/// The published v2 or v3 mod registry catalogue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub schema: u32,
    pub serial: u64,
    pub generated: String,
    #[serde(default)]
    pub builds: Vec<Build>,
    pub categories: Vec<Category>,
    pub projects: Vec<Project>,
    pub revoked: Vec<Revoked>,
    /// Publisher-curated sets of listed projects; an index from before collections has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<Collection>,
}

/// A set of listed projects curated by the one account that owns all of their repositories.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    /// Permanent 8-character base62 identity, never a project's.
    pub id: String,
    pub name: String,
    pub summary: String,
    /// Longer text, `""` when the collection has none.
    #[serde(default)]
    pub description: String,
    /// The GitHub account that owns every member's repository.
    pub publisher: String,
    /// Relative path under `pages/<collection>/`.
    pub icon: String,
    /// Listed projects in the collection's own order.
    pub members: Vec<Member>,
}

/// One project in a collection, and whether it is picked when a player opens the collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub project: String,
    pub default: bool,
}

/// One offered Sunrise game build listed in the registry index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    /// Exact Sunrise build ID (`<mc>-<semver>` or `<channel>-[<mc>-]<YYYY-MM-DD>-<short>`).
    pub id: String,
    /// Full 40-character lowercase Git commit SHA of the game build's SDK.
    pub commit: String,
    /// Canonical Minecraft game line (`26.3`, `26.4`, `26.4.1`); required in schema 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

impl Build {
    /// Returns the declared Minecraft game line, falling back to the line implied by `self.id`.
    pub fn game_line(&self) -> Option<&str> {
        self.game.as_deref().or_else(|| build_game_line(&self.id))
    }
}

/// One registry-owned category row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub icon: String,
    pub kinds: Vec<Kind>,
}

/// One registered project with at least one published release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Permanent 8-character base62 project identity.
    pub id: String,
    /// Unique URL slug (`[a-z0-9_-]+`).
    pub slug: String,
    /// In-game mod ID (`[a-z0-9_]{1,64}`, portable filename). Not unique across projects.
    #[serde(rename = "mod")]
    pub mod_id: String,
    pub kind: Kind,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub authors: Vec<String>,
    pub owners: Vec<String>,
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issues: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Relative path under `pages/<project>/`.
    pub icon: String,
    pub screenshots: Vec<Screenshot>,
    #[serde(default)]
    pub categories: Vec<String>,
    pub repository: Repository,
    /// Expected signer workflow path (without `@ref`).
    pub workflow: String,
    pub releases: Vec<Release>,
}

/// One gallery screenshot entry on a project's page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screenshot {
    /// Relative path under `pages/<project>/`.
    pub path: String,
    #[serde(default)]
    pub caption: String,
}

/// The GitHub repository that owns a registered project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    /// Permanent positive numeric GitHub repository ID.
    pub id: u64,
    /// Current `owner/repo` display name.
    pub name: String,
    /// Package folder inside the repository (`.` for root).
    pub path: String,
}

/// One published release of a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// Publication date (`YYYY-MM-DD`).
    pub published: String,
    /// Exact Sunrise build ID this release was built for.
    pub sunrise: String,
    /// Full signer workflow reference (`<project.workflow>@refs/tags/release-v<number>`).
    pub workflow: String,
    /// Numeric GitHub ID of the repository this release was signed from; absent in older indexes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<u64>,
    /// Exact Sunrise build IDs this release is known to fit.
    pub fits: Vec<String>,
    /// Exact Sunrise build IDs this release is definitively known not to fit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub does_not_fit: Vec<String>,
    /// Original jars Modrinth no longer serves; left out when empty.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "unavailable_jars"
    )]
    pub jar_unavailable: Vec<JarRef>,
    /// Builds where a required dependency has no release; left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependency_unavailable: Vec<DependencyUnavailable>,
    pub file: File,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

fn unavailable_jars<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<JarRef>, D::Error> {
    #[derive(Deserialize)]
    struct Unavailable {
        id: String,
        version: String,
        sha512: String,
    }
    Vec::<Unavailable>::deserialize(deserializer)?
        .into_iter()
        .map(|jar| JarRef::new(jar.id, jar.version, jar.sha512).map_err(serde::de::Error::custom))
        .collect()
}

/// Three-way compatibility verdict for a release against a specific Sunrise game build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FitVerdict {
    /// The build ID is listed in `fits`.
    Fits,
    /// The build ID is listed in `does_not_fit`.
    DoesNotFit,
    /// The build ID appears in neither `fits` nor `does_not_fit`.
    Unknown,
}

/// The downloadable `.smod` artifact and its Sigstore attestation bundle URL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub attestation: String,
}

/// One declared dependency of a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    /// Target in-game mod slot (`[a-z0-9_]{1,64}`, portable filename).
    #[serde(rename = "mod")]
    pub mod_id: String,
    /// The semver range the provider's release must satisfy, as written in the mod's manifest.
    pub version: semver::VersionReq,
    /// Optional pinned provider project ID (8-char base62).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub required: bool,
}

/// A required dependency of a release that has no release for one Sunrise build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyUnavailable {
    /// Exact Sunrise build ID.
    pub build: String,
    /// In-game mod slot of the required dependency that can't be satisfied on `build`.
    #[serde(rename = "mod")]
    pub mod_id: String,
}

/// A takedown row: without `sha256`, the whole project is taken down; otherwise only that digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub reason: String,
    pub date: String,
}

/// Why verifying or parsing a signed registry catalogue failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyError {
    /// No trusted registry public key is configured in this build.
    KeyNotConfigured,
    /// The minisign signature could not be decoded or did not verify against any trusted key.
    BadSignature(String),
    /// The verified payload is not a valid index for the expected schema (refused whole, no salvage).
    Malformed(String),
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VerifyError::KeyNotConfigured => f.write_str("registry key not configured"),
            VerifyError::BadSignature(reason) => {
                write!(f, "bad registry index signature: {reason}")
            }
            VerifyError::Malformed(reason) => write!(f, "malformed registry index: {reason}"),
        }
    }
}

impl std::error::Error for VerifyError {}

impl Release {
    /// Three-way fit verdict for `build` using only the generated `fits` and `does_not_fit` lists.
    pub fn fit_verdict(&self, build: &str) -> FitVerdict {
        if self.fits.iter().any(|entry| entry == build) {
            FitVerdict::Fits
        } else if self.does_not_fit.iter().any(|entry| entry == build) {
            FitVerdict::DoesNotFit
        } else {
            FitVerdict::Unknown
        }
    }

    /// True when the release's computed fit list names `build` exactly.
    pub fn fits_build(&self, build: &str) -> bool {
        self.fit_verdict(build) == FitVerdict::Fits
    }
}

impl Project {
    /// The repository ID `release` was signed from: its own row's, else the project's.
    pub fn release_repository(&self, release: &Release) -> u64 {
        release.repository.unwrap_or(self.repository.id)
    }

    /// Releases whose computed fit list names `build` exactly.
    pub fn releases_fitting<'a>(&'a self, build: &'a str) -> impl Iterator<Item = &'a Release> {
        self.releases.iter().filter(move |r| r.fits_build(build))
    }

    /// Verifies that `bytes` match the SHA-256 embedded in a content-addressed image path.
    pub fn verify_image_bytes(&self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        verify_image_bytes(&self.id, relative_path, bytes)
    }
}

impl Index {
    fn parse_bytes_for_schema(bytes: &[u8], expected_schema: u32) -> Result<Self, VerifyError> {
        if bytes.len() as u64 > MAX_INDEX {
            return Err(VerifyError::Malformed(format!(
                "registry index exceeds {MAX_INDEX} bytes"
            )));
        }
        let text = std::str::from_utf8(bytes).map_err(|e| {
            VerifyError::Malformed(format!("registry index is not valid UTF-8: {e}"))
        })?;
        let index: Index = serde_json::from_str(text).map_err(|e| {
            VerifyError::Malformed(format!("invalid registry v{expected_schema} JSON: {e}"))
        })?;
        validate::check_index(&index, expected_schema)?;
        Ok(index)
    }

    /// Parses exact UTF-8 bytes of a schema-2 `index.json` strictly.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_bytes_for_schema(bytes, SCHEMA).map_err(malformed_reason)
    }

    /// Parses exact UTF-8 bytes of a schema-3 `index.json` strictly.
    pub fn parse_bytes_v3(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_bytes_for_schema(bytes, SCHEMA_V3).map_err(malformed_reason)
    }

    /// Parses a schema-2 `index.json` string strictly.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_bytes(text.as_bytes())
    }

    /// Parses a schema-3 `index.json` string strictly.
    pub fn parse_v3(text: &str) -> Result<Self, String> {
        Self::parse_bytes_v3(text.as_bytes())
    }

    /// Validates every schema-2 structural invariant. Any violation rejects the whole index.
    pub fn check(&self) -> Result<(), String> {
        validate::check_index(self, SCHEMA).map_err(malformed_reason)
    }

    /// Validates every schema-3 structural invariant. Any violation rejects the whole index.
    pub fn check_v3(&self) -> Result<(), String> {
        validate::check_index(self, SCHEMA_V3).map_err(malformed_reason)
    }

    /// Finds a collection by its permanent ID.
    pub fn collection(&self, id: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    /// Finds an offered build by its exact build ID.
    pub fn build(&self, id: &str) -> Option<&Build> {
        self.builds.iter().find(|b| b.id == id)
    }

    /// Finds a project by its permanent 8-character project ID.
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// Finds a project by its unique page slug.
    pub fn project_by_slug(&self, slug: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.slug == slug)
    }

    /// Lists all projects providing the given in-game `mod` slot. Order carries no preference.
    pub fn projects_for_mod<'a>(&'a self, mod_id: &'a str) -> impl Iterator<Item = &'a Project> {
        self.projects.iter().filter(move |p| p.mod_id == mod_id)
    }

    /// Returns the matching takedown row for `project`.
    pub fn revoked(&self, project: &str, sha256: Option<&str>) -> Option<&Revoked> {
        self.revoked.iter().find(|row| {
            row.project == project
                && match (&row.sha256, sha256) {
                    (None, _) => true,
                    (Some(taken), Some(hash)) => taken.eq_ignore_ascii_case(hash),
                    (Some(_), None) => false,
                }
        })
    }

    /// Returns any exact-digest takedown row matching `sha256`, regardless of project ownership.
    pub fn revoked_by_sha256(&self, sha256: &str) -> Option<&Revoked> {
        self.revoked.iter().find(|row| {
            row.sha256
                .as_deref()
                .is_some_and(|taken| taken.eq_ignore_ascii_case(sha256))
        })
    }

    /// Finds every `(Project, Release)` pair providing `mod_id` whose archive SHA-256 equals `sha256`.
    pub fn releases_by_sha256(&self, mod_id: &str, sha256: &str) -> Vec<(&Project, &Release)> {
        self.projects
            .iter()
            .filter(|project| project.mod_id == mod_id)
            .flat_map(|project| {
                project
                    .releases
                    .iter()
                    .filter(|release| release.file.sha256.eq_ignore_ascii_case(sha256))
                    .map(move |release| (project, release))
            })
            .collect()
    }

    /// Parses `self.generated` as UTC Unix seconds.
    pub fn generated_unix_seconds(&self) -> Result<i64, String> {
        parse_rfc3339_utc(&self.generated)
    }

    /// True when `self.generated` is at least [`STALE_AFTER_SECS`] older than `now_unix_seconds`.
    pub fn is_stale_at(&self, now_unix_seconds: i64) -> bool {
        self.generated_unix_seconds()
            .is_ok_and(|generated| now_unix_seconds.saturating_sub(generated) >= STALE_AFTER_SECS)
    }
}

fn malformed_reason(error: VerifyError) -> String {
    match error {
        VerifyError::Malformed(reason) | VerifyError::BadSignature(reason) => reason,
        VerifyError::KeyNotConfigured => error.to_string(),
    }
}

fn verify_signature_with_comment(
    bytes: &[u8],
    signature: &str,
    keys: &[&str],
    comment_ok: impl FnOnce(&str) -> bool,
) -> Result<(), VerifyError> {
    let active_keys: Vec<&str> = keys
        .iter()
        .copied()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .collect();
    if active_keys.is_empty() {
        return Err(VerifyError::KeyNotConfigured);
    }
    let decoded = minisign_verify::Signature::decode(signature)
        .map_err(|e| VerifyError::BadSignature(format!("invalid minisign signature: {e}")))?;
    if !comment_ok(decoded.trusted_comment()) {
        return Err(VerifyError::BadSignature(
            "signature trusted comment does not match expected registry schema".into(),
        ));
    }
    for key_text in active_keys {
        let Ok(public_key) = parse_public_key(key_text) else {
            continue;
        };
        if public_key.verify(bytes, &decoded, false).is_ok() {
            return Ok(());
        }
    }
    Err(VerifyError::BadSignature(
        "signature does not match any trusted registry key".into(),
    ))
}

/// Verifies a prehashed minisign signature for schema 2, rejecting v3 domain signatures.
pub fn verify_signature(bytes: &[u8], signature: &str, keys: &[&str]) -> Result<(), VerifyError> {
    verify_signature_with_comment(bytes, signature, keys, |comment| {
        comment != TRUSTED_COMMENT_V3
    })
}

/// Verifies a prehashed minisign signature for schema 3, requiring [`TRUSTED_COMMENT_V3`].
pub fn verify_signature_v3(
    bytes: &[u8],
    signature: &str,
    keys: &[&str],
) -> Result<(), VerifyError> {
    verify_signature_with_comment(bytes, signature, keys, |comment| {
        comment == TRUSTED_COMMENT_V3
    })
}

/// Verifies `signature` for schema 2 over exact `bytes`, then parses and validates schema 2.
pub fn verify_and_parse(
    bytes: &[u8],
    signature: &str,
    keys: &[&str],
) -> Result<Index, VerifyError> {
    verify_signature(bytes, signature, keys)?;
    Index::parse_bytes_for_schema(bytes, SCHEMA)
}

/// Verifies `signature` for schema 3 over exact `bytes`, then parses and validates schema 3.
pub fn verify_and_parse_v3(
    bytes: &[u8],
    signature: &str,
    keys: &[&str],
) -> Result<Index, VerifyError> {
    verify_signature_v3(bytes, signature, keys)?;
    Index::parse_bytes_for_schema(bytes, SCHEMA_V3)
}

fn parse_public_key(text: &str) -> Result<minisign_verify::PublicKey, minisign_verify::Error> {
    if text.contains('\n') {
        minisign_verify::PublicKey::decode(text)
    } else {
        minisign_verify::PublicKey::from_base64(text)
    }
}

/// Resolves a relative image path (`pages/<project>/...`) against the directory of `index_url`.
pub fn image_url(index_url: &str, relative_path: &str) -> Option<String> {
    if !validate::is_safe_relative_url_path(relative_path) || !relative_path.starts_with("pages/") {
        return None;
    }
    let without_query = index_url.split(['?', '#']).next()?;
    let (base, _) = without_query.rsplit_once('/')?;
    Some(format!("{base}/{relative_path}"))
}

/// Extracts the expected lowercase 64-hex SHA-256 digest from a content-addressed image path.
pub fn content_addressed_image_sha256<'a>(
    project_id: &str,
    relative_path: &'a str,
) -> Result<&'a str, String> {
    if !valid_project_id(project_id) {
        return Err(format!("invalid project id {project_id:?}"));
    }
    let expected_prefix = format!("pages/{project_id}/");
    let Some(file_name) = relative_path.strip_prefix(&expected_prefix) else {
        return Err(format!(
            "expected image path under {expected_prefix:?}, got {relative_path:?}"
        ));
    };
    if file_name.contains('/') || file_name.contains('\\') {
        return Err(format!(
            "expected a flat content-addressed image name under {expected_prefix:?}, got {relative_path:?}"
        ));
    }
    let digest = file_name
        .strip_suffix(".png")
        .or_else(|| file_name.strip_suffix(".jpg"))
        .ok_or_else(|| {
            format!("expected a .png or .jpg content-addressed image path, got {relative_path:?}")
        })?;
    validate::check_hex64(digest)
        .map_err(|e| format!("image path {relative_path:?}: {}", malformed_reason(e)))?;
    Ok(digest)
}

/// Verifies that fetched `bytes` match the SHA-256 embedded in a content-addressed image path.
pub fn verify_image_bytes(
    project_id: &str,
    relative_path: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let expected = content_addressed_image_sha256(project_id, relative_path)?;
    let actual = crate::index::sha256(bytes);
    if actual != expected {
        return Err(format!(
            "image {relative_path:?} hash mismatch: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
