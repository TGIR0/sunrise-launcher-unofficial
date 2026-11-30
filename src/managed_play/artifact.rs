//! Exact identity of an installed executable and the files it reads beside itself.
use super::{digest_file, plain_file, require_dir, unsettled, validate_tag};
use crate::{
    backend,
    native_mods::{sdk_cache::GameSlices, Cancellation},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Artifact {
    pub(super) tag: String,
    executable: [u8; 32],
    runtime: [u8; 32],
}

impl Artifact {
    pub(super) fn capture(tag: &str) -> Result<Self, String> {
        validate_tag(tag)?;
        Self::capture_at(tag, &backend::version_dir(tag))
    }

    pub(crate) fn capture_at(tag: &str, dir: &Path) -> Result<Self, String> {
        Self::installed(dir, tag, None)
    }

    pub(crate) const ARCHIVE_RECEIPT: &str = ".sunrise-archive.json";
    pub(crate) const SDK_RECEIPT: &str = ".sunrise-sdk.json";

    /// Record the extracted image before its cache name and completion marker are published.
    pub(crate) fn record_archive(dir: &Path, tag: &str, archive: &str) -> Result<(), String> {
        let image = Self::image(dir, tag, Some(archive), None)?;
        let path = dir.join(Self::ARCHIVE_RECEIPT);
        let file = fs::File::create_new(&path).map_err(|error| at(&path, error))?;
        serde_json::to_writer(
            file,
            &ArchiveReceipt {
                archive: archive.to_owned(),
                image,
            },
        )
        .map_err(|error| at(&path, error.into()))
    }

    pub(crate) fn record_sdk(dir: &Path, tag: &str, sdk: GameSlices) -> Result<(), String> {
        let image = Self::image(dir, tag, None, Some(&sdk))?;
        let path = dir.join(Self::SDK_RECEIPT);
        let file = fs::File::create_new(&path).map_err(|error| at(&path, error))?;
        serde_json::to_writer(file, &SdkReceipt { sdk, image })
            .map_err(|error| at(&path, error.into()))
    }

    /// Accept a deferred archive only when its digest and the current executable/runtime
    /// match the image recorded after verifying and extracting that archive.
    pub(crate) fn matches_archive(dir: &Path, tag: &str, archive: &str) -> bool {
        Self::from_archive(dir, tag, archive).is_ok()
    }

    pub(crate) fn from_archive(dir: &Path, tag: &str, archive: &str) -> Result<Self, String> {
        Self::installed(dir, tag, Some(Source::Archive(archive)))
    }

    pub(crate) fn from_sdk(dir: &Path, tag: &str, index: &str) -> Result<Self, String> {
        Self::installed(dir, tag, Some(Source::Sdk(index)))
    }

    fn installed(dir: &Path, tag: &str, expected: Option<Source<'_>>) -> Result<Self, String> {
        require_dir(dir)?;
        let complete = dir.join(".installed");
        if super::open_if_file(&complete)?.is_none() {
            return Err(at(&complete, io::ErrorKind::NotFound.into()));
        }
        let path = dir.join(Self::ARCHIVE_RECEIPT);
        let archive: Option<ArchiveReceipt> = receipt(&path)?;
        let sdk: Option<SdkReceipt> = receipt(&dir.join(Self::SDK_RECEIPT))?;
        let (source, saved) = match (&archive, &sdk) {
            (Some(_), Some(_)) => return Err(unsettled!()),
            (Some(receipt), None) => (
                Some(Source::Archive(&receipt.archive)),
                Some(&receipt.image),
            ),
            (None, Some(receipt)) => (Some(Source::Sdk(&receipt.sdk.index)), Some(&receipt.image)),
            (None, None) => (None, None),
        };
        if expected.is_some_and(|expected| source != Some(expected))
            || source.is_some_and(|source| {
                let (Source::Archive(digest) | Source::Sdk(digest)) = source;
                !backend::installation::valid_archive_digest(digest)
            })
        {
            return Err(unsettled!());
        }
        let image = Self::image(
            dir,
            tag,
            archive.as_ref().map(|receipt| receipt.archive.as_str()),
            sdk.as_ref().map(|receipt| &receipt.sdk),
        )?;
        if saved.is_some_and(|saved| *saved != image) {
            return Err(unsettled!());
        }
        Ok(image)
    }

    fn image(
        dir: &Path,
        tag: &str,
        archive: Option<&str>,
        sdk: Option<&GameSlices>,
    ) -> Result<Self, String> {
        let path = dir.join(backend::CLIENT);
        let Some(executable) = digest_file(&path)? else {
            return Err(at(&path, io::ErrorKind::NotFound.into()));
        };
        let mut hash = Sha256::new();
        item(
            &mut hash,
            Self::ARCHIVE_RECEIPT.as_bytes(),
            archive.map(|archive| Sha256::digest(archive).into()),
        );
        if let Some(sdk) = sdk {
            let bytes = serde_json::to_vec(sdk).map_err(|error| error.to_string())?;
            item(
                &mut hash,
                Self::SDK_RECEIPT.as_bytes(),
                Some(Sha256::digest(bytes).into()),
            );
        }
        // Keep existing static receipts and Play journals valid when there is no deps/ tree.
        if let Some(deps) = tree(&dir.join("deps"), false)? {
            item(&mut hash, b"deps", Some(deps));
        }
        for file in [
            backend::GAME_BUILD_ARCHITECTURE,
            "sunrise-release.json",
            "research-lock.json",
            "native-mods.json",
            crate::preparer::BINARY,
        ] {
            item(&mut hash, file.as_bytes(), digest_file(&dir.join(file))?);
        }
        for name in [
            "native-data",
            "native-content",
            sunrise_launcher_smod::mod_list::NATIVE_DIR,
        ] {
            item(&mut hash, name.as_bytes(), tree(&dir.join(name), false)?);
        }
        for entry in entries(dir).map_err(String::from)? {
            let name = entry.file_name();
            let lower = name.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".dll")
                || lower.ends_with(".dylib")
                || lower.ends_with(".so")
                || lower.contains(".so.")
            {
                let path = entry.path();
                let image = digest_file(&path)?;
                if image.is_none() {
                    return Err(at(&path, io::ErrorKind::NotFound.into()));
                }
                item(&mut hash, name.as_encoded_bytes(), image);
            }
        }
        Ok(Self {
            tag: tag.into(),
            executable,
            runtime: hash.finalize().into(),
        })
    }

    pub(super) fn verify_program(&self, path: &Path) -> Result<(), String> {
        if digest_file(path)? != Some(self.executable) {
            return Err(unsettled!());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveReceipt {
    archive: String,
    image: Artifact,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source<'a> {
    Archive(&'a str),
    Sdk(&'a str),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SdkReceipt {
    sdk: GameSlices,
    image: Artifact,
}

fn receipt<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    super::optional_bytes(path)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|error| at(path, error.into())))
        .transpose()
}

pub(super) fn tree(path: &Path, resources: bool) -> Result<Option<[u8; 32]>, String> {
    Ok(tree_with_workers(path, resources, super::pool::workers(), None)?.map(|(digest, _)| digest))
}

/// What a directory holds, in the order its digest folds it: files by the index of their
/// own digest in the list the workers hash.
enum Node {
    Dir(Vec<(std::ffi::OsString, Node)>),
    File(usize),
}

/// One file discovered while walking a tree, with its metadata and UTF-8 relative path
/// (if representable in the tab-separated stamp manifest).
pub(super) struct WalkedFile {
    pub(super) rel_path: Option<String>,
    pub(super) path: PathBuf,
    pub(super) size: u64,
    pub(super) mtime: Option<(i64, u32)>,
    #[cfg(unix)]
    pub(super) ino: u64,
    #[cfg(unix)]
    pub(super) ctime: Option<(i64, u32)>,
}

/// One file's recorded stamp and SHA-256 digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileStamp {
    pub(super) rel_path: String,
    pub(super) size: u64,
    pub(super) mtime_secs: i64,
    pub(super) mtime_nanos: u32,
    #[cfg(unix)]
    pub(super) ino: u64,
    #[cfg(unix)]
    pub(super) ctime_secs: i64,
    #[cfg(unix)]
    pub(super) ctime_nanos: u32,
    pub(super) sha256: [u8; 32],
}

/// Cached per-file stamp loaded from `stamps.tsv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StampEntry {
    pub(super) size: u64,
    pub(super) mtime_secs: i64,
    pub(super) mtime_nanos: u32,
    #[cfg(unix)]
    pub(super) ino: u64,
    #[cfg(unix)]
    pub(super) ctime_secs: i64,
    #[cfg(unix)]
    pub(super) ctime_nanos: u32,
    pub(super) sha256: [u8; 32],
}

/// Parsed `stamps.tsv` manifest with its own mtime for Git-style racily-clean detection.
pub(super) struct StampCache {
    pub(super) stamps_mtime: (i64, u32),
    pub(super) entries: std::collections::HashMap<String, StampEntry>,
}

/// Result of hashing a whole tree, with per-file stamps when every file has a valid key and mtime.
pub(super) struct TreeHash {
    pub(super) digest: [u8; 32],
    pub(super) files: usize,
    pub(super) stamps: Option<Vec<FileStamp>>,
}

/// Result of verifying a tree against a [`StampCache`].
pub(super) struct FastTreeHash {
    pub(super) digest: [u8; 32],
    pub(super) files: usize,
    pub(super) rehashed: usize,
    pub(super) stamps: Option<Vec<FileStamp>>,
}

/// Convert a file's modified timestamp to a bijective `(secs, nanos)` pair relative to `UNIX_EPOCH`.
pub(super) fn mtime_of(meta: &fs::Metadata) -> Option<(i64, u32)> {
    let mtime = meta.modified().ok()?;
    match mtime.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => Some((i64::try_from(d.as_secs()).ok()?, d.subsec_nanos())),
        Err(e) => {
            let d = e.duration();
            let secs = i64::try_from(d.as_secs()).ok()?;
            if d.subsec_nanos() == 0 {
                Some((-secs, 0))
            } else {
                Some((-secs - 1, 1_000_000_000 - d.subsec_nanos()))
            }
        }
    }
}

#[cfg(unix)]
fn ctime_of(meta: &fs::Metadata) -> Option<(i64, u32)> {
    use std::os::unix::fs::MetadataExt;
    let nanos = u32::try_from(meta.ctime_nsec()).ok()?;
    (nanos < 1_000_000_000).then_some((meta.ctime(), nanos))
}

/// [`tree`] on `workers` threads, with the number of files it hashed. The walk and the fold
/// run in the one fixed order of the serial digest; only the file hashes run in parallel.
pub(super) fn tree_with_workers(
    path: &Path,
    resources: bool,
    workers: usize,
    stop: Option<&Cancellation>,
) -> Result<Option<([u8; 32], usize)>, String> {
    Ok(tree_with_stamps(path, resources, workers, stop, None)?
        .map(|hashed| (hashed.digest, hashed.files)))
}

pub(super) fn tree_with_stamps(
    path: &Path,
    resources: bool,
    workers: usize,
    stop: Option<&Cancellation>,
    on_done: Option<&(dyn Fn(usize, usize) + Sync)>,
) -> Result<Option<TreeHash>, String> {
    let Some(WalkedTree { root, files }) =
        walk_tree(path, resources, stop).map_err(String::from)?
    else {
        return Ok(None);
    };
    let digests = super::pool::run_with_progress(
        &files,
        workers,
        stop,
        on_done,
        || vec![0u8; 64 * 1024],
        |buffer, file| digest_open(&file.path, buffer),
    )?;
    let digest = fold(&root, &digests);
    let stamps = collect_stamps(&files, &digests);
    Ok(Some(TreeHash {
        digest,
        files: files.len(),
        stamps,
    }))
}

pub(super) fn walk_resources(path: &Path, stop: Option<&Cancellation>) -> Option<Vec<WalkedFile>> {
    walk_tree(path, true, stop)
        .ok()
        .flatten()
        .map(|tree| tree.files)
}

/// Verify a tree using cached per-file stamps (size and mtime, plus inode and ctime on Unix),
/// hashing only files whose stamp changed, is missing, or is racily clean, then folding the full
/// Merkle tree digest. Returns `None` if the tree is missing, unreadable, or contains invalid entries.
pub(super) fn tree_with_stamp_cache(
    path: &Path,
    resources: bool,
    workers: usize,
    cache: &StampCache,
) -> Option<FastTreeHash> {
    let WalkedTree { root, files } = walk_tree(path, resources, None).ok()??;
    let mut digests = vec![[0u8; 32]; files.len()];
    let mut to_hash = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let cached = file
            .rel_path
            .as_deref()
            .and_then(|rel| cache.entries.get(rel))
            .filter(|entry| stamp_matches(entry, file, cache.stamps_mtime));
        if let Some(entry) = cached {
            digests[index] = entry.sha256;
        } else {
            to_hash.push(index);
        }
    }
    let rehashed = to_hash.len();
    if !to_hash.is_empty() {
        let fresh = super::pool::run_with_progress(
            &to_hash,
            workers,
            None,
            None,
            || vec![0u8; 64 * 1024],
            |buffer, &index| digest_open(&files[index].path, buffer),
        )
        .ok()?;
        for (index, hash) in to_hash.into_iter().zip(fresh) {
            digests[index] = hash;
        }
    }
    let digest = fold(&root, &digests);
    let stamps = (rehashed > 0)
        .then(|| collect_stamps(&files, &digests))
        .flatten();
    Some(FastTreeHash {
        digest,
        files: files.len(),
        rehashed,
        stamps,
    })
}

fn stamp_matches(entry: &StampEntry, file: &WalkedFile, stamps_mtime: (i64, u32)) -> bool {
    let Some((mtime_secs, mtime_nanos)) = file.mtime else {
        return false;
    };
    if entry.size != file.size
        || entry.mtime_secs != mtime_secs
        || entry.mtime_nanos != mtime_nanos
        || (mtime_secs, mtime_nanos) >= stamps_mtime
    {
        return false;
    }
    #[cfg(unix)]
    {
        let Some((ctime_secs, ctime_nanos)) = file.ctime else {
            return false;
        };
        if entry.ino != file.ino
            || entry.ctime_secs != ctime_secs
            || entry.ctime_nanos != ctime_nanos
            || (ctime_secs, ctime_nanos) >= stamps_mtime
        {
            return false;
        }
    }
    true
}

fn collect_stamps(files: &[WalkedFile], digests: &[[u8; 32]]) -> Option<Vec<FileStamp>> {
    files
        .iter()
        .zip(digests)
        .map(|(file, &sha256)| {
            let rel_path = file.rel_path.clone()?;
            let (mtime_secs, mtime_nanos) = file.mtime?;
            #[cfg(unix)]
            let (ctime_secs, ctime_nanos) = file.ctime?;
            Some(FileStamp {
                rel_path,
                size: file.size,
                mtime_secs,
                mtime_nanos,
                #[cfg(unix)]
                ino: file.ino,
                #[cfg(unix)]
                ctime_secs,
                #[cfg(unix)]
                ctime_nanos,
                sha256,
            })
        })
        .collect()
}

struct TreeError(String);

impl From<TreeError> for String {
    fn from(error: TreeError) -> Self {
        error.0
    }
}

struct WalkedTree {
    root: Vec<(std::ffi::OsString, Node)>,
    files: Vec<WalkedFile>,
}

fn walk_tree(
    path: &Path,
    resources: bool,
    stop: Option<&Cancellation>,
) -> Result<Option<WalkedTree>, TreeError> {
    let device = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && plain_file(&meta) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                meta.dev()
            }
            #[cfg(not(unix))]
            {
                0
            }
        }
        Ok(_) => return Err(TreeError(at(path, io::ErrorKind::InvalidData.into()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(TreeError(at(path, e))),
    };
    let mut files = Vec::new();
    let root = directory(path, Some(""), 0, device, resources, stop, &mut files)?;
    Ok(Some(WalkedTree { root, files }))
}

fn child_rel_path(prefix: Option<&str>, name: &std::ffi::OsStr) -> Option<String> {
    let prefix = prefix?;
    let name = name.to_str()?;
    if name.contains(['\t', '\n', '\r']) {
        return None;
    }
    if prefix.is_empty() {
        Some(name.to_owned())
    } else {
        Some(format!("{prefix}/{name}"))
    }
}

fn directory(
    path: &Path,
    prefix: Option<&str>,
    depth: usize,
    _device: u64,
    resources: bool,
    stop: Option<&Cancellation>,
    files: &mut Vec<WalkedFile>,
) -> Result<Vec<(std::ffi::OsString, Node)>, TreeError> {
    if depth > 64 {
        return Err(TreeError(at(path, io::ErrorKind::InvalidData.into())));
    }
    if let Some(stop) = stop {
        stop.check().map_err(TreeError)?;
    }
    let mut nodes = Vec::new();
    for entry in entries(path)? {
        let name = entry.file_name();
        if depth == 0 && resources && super::resources::generated_cache(&name) {
            continue;
        }
        let entry_path = entry.path();
        let meta = fs::symlink_metadata(&entry_path).map_err(|e| TreeError(at(&entry_path, e)))?;
        if !plain_file(&meta) {
            return Err(TreeError(at(
                &entry_path,
                io::ErrorKind::InvalidData.into(),
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if _device != meta.dev() {
                return Err(TreeError(at(
                    &entry_path,
                    io::ErrorKind::InvalidData.into(),
                )));
            }
        }
        let rel = child_rel_path(prefix, &name);
        let node = if meta.is_dir() {
            Node::Dir(directory(
                &entry_path,
                rel.as_deref(),
                depth + 1,
                _device,
                resources,
                stop,
                files,
            )?)
        } else if meta.is_file() {
            #[cfg(unix)]
            use std::os::unix::fs::MetadataExt;
            files.push(WalkedFile {
                rel_path: rel,
                path: entry_path,
                size: meta.len(),
                mtime: mtime_of(&meta),
                #[cfg(unix)]
                ino: meta.ino(),
                #[cfg(unix)]
                ctime: ctime_of(&meta),
            });
            Node::File(files.len() - 1)
        } else {
            return Err(TreeError(at(
                &entry_path,
                io::ErrorKind::InvalidData.into(),
            )));
        };
        nodes.push((name, node));
    }
    Ok(nodes)
}

/// Hash one file through the handle it was opened as. The walk already refused links with
/// `symlink_metadata`; checking the open handle again covers the file being swapped since.
fn digest_open(path: &PathBuf, buffer: &mut [u8]) -> Result<[u8; 32], String> {
    let mut file = fs::File::open(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => at(path, io::ErrorKind::NotFound.into()),
        _ => at(path, e),
    })?;
    let meta = file.metadata().map_err(|e| at(path, e))?;
    if !meta.is_file() || !plain_file(&meta) {
        return Err(at(path, io::ErrorKind::InvalidData.into()));
    }
    let mut hash = Sha256::new();
    loop {
        match file.read(buffer) {
            Ok(0) => break,
            Ok(n) => hash.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(at(path, e)),
        }
    }
    Ok(hash.finalize().into())
}

fn fold(nodes: &[(std::ffi::OsString, Node)], digests: &[[u8; 32]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for (name, node) in nodes {
        let image = match node {
            Node::Dir(children) => {
                hash.update(b"d");
                fold(children, digests)
            }
            Node::File(index) => {
                hash.update(b"f");
                digests[*index]
            }
        };
        item(&mut hash, name.as_encoded_bytes(), Some(image));
    }
    hash.finalize().into()
}

fn entries(path: &Path) -> Result<Vec<fs::DirEntry>, TreeError> {
    let read = || fs::read_dir(path)?.collect::<io::Result<Vec<_>>>();
    let mut entries = read().map_err(|e| TreeError(at(path, e)))?;
    entries.sort_unstable_by_key(fs::DirEntry::file_name);
    Ok(entries)
}

fn item(hash: &mut Sha256, name: &[u8], image: Option<[u8; 32]>) {
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name);
    match image {
        None => hash.update([0]),
        Some(bytes) => {
            hash.update([1]);
            hash.update(bytes);
        }
    }
}

fn at(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_covers_library_native_payload_and_architecture_but_not_logs() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fs::write(dir.join(backend::CLIENT), b"game").unwrap();
        fs::write(dir.join(".installed"), []).unwrap();
        fs::create_dir(dir.join("native-data")).unwrap();
        fs::create_dir_all(dir.join("deps/nested")).unwrap();
        let paths = [
            "native.dll",
            "deps/nested/libsdk.so",
            "native-data/data.json",
            backend::GAME_BUILD_ARCHITECTURE,
        ];
        for path in paths {
            fs::write(dir.join(path), b"original").unwrap();
        }
        let capture = || Artifact::capture_at("tag", dir).unwrap();
        let sealed = capture();
        fs::write(dir.join("latest.log"), b"mutable game log").unwrap();
        assert_eq!(sealed, capture());
        for path in paths {
            fs::write(dir.join(path), b"different").unwrap();
            assert_ne!(sealed, capture(), "{path}");
            fs::write(dir.join(path), b"original").unwrap();
            assert_eq!(sealed, capture(), "{path}");
        }
        fs::write(dir.join("extra.so.1"), b"extra library").unwrap();
        assert_ne!(sealed, capture());
    }

    /// The digest v1.3.4's serial `artifact::tree` gave this fixture, computed once from that
    /// algorithm and committed so no later change can move it.
    const GOLDEN: &str = "5d3eb036328857245589db22a45054920121f1b26a9690ff94b2759ac8189d07";
    #[cfg(target_os = "linux")]
    const GOLDEN_CASE: &str = "1a08ece88d725eca4c7b167f093c102a908c1e542dde2e9850d1089d2ad46af2";

    fn hex(digest: [u8; 32]) -> String {
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn fixture(dir: &Path) {
        for sub in ["empty-dir", "nested/deep/deeper", "nested/a/b"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        for (path, bytes) in [
            ("Alpha.txt", &b"alpha-data"[..]),
            ("Zebra.txt", b"zebra"),
            ("beta.txt", b""),
            ("caf\u{e9}.txt", b"latte"),
            ("nested/deep/deeper/leaf.bin", &big),
            ("nested/empty.txt", b""),
            ("nested/a/b/file.txt", b"x"),
        ] {
            fs::write(dir.join(path), bytes).unwrap();
        }
    }

    #[test]
    fn tree_digest_is_the_serial_v1_3_4_digest_for_any_worker_count() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        for workers in [1, 2, 5] {
            let (digest, files) = tree_with_workers(temp.path(), false, workers, None)
                .unwrap()
                .unwrap();
            assert_eq!(hex(digest), GOLDEN, "{workers} workers");
            assert_eq!(files, 7);
        }
        assert_eq!(hex(tree(temp.path(), false).unwrap().unwrap()), GOLDEN);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn names_differing_only_in_case_keep_their_byte_order() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("Same.txt"), b"upper").unwrap();
        fs::write(temp.path().join("same.txt"), b"lower").unwrap();
        for workers in [1, 2] {
            let (digest, _) = tree_with_workers(temp.path(), false, workers, None)
                .unwrap()
                .unwrap();
            assert_eq!(hex(digest), GOLDEN_CASE);
        }
    }

    #[test]
    fn the_generated_cache_is_skipped_only_at_the_top_when_asked() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        fs::write(temp.path().join("sunrise-data.bin"), b"cache").unwrap();
        fs::write(temp.path().join("sunrise-data.bin.42.tmp"), b"cache").unwrap();
        assert_eq!(hex(tree(temp.path(), true).unwrap().unwrap()), GOLDEN);
        assert_ne!(hex(tree(temp.path(), false).unwrap().unwrap()), GOLDEN);
        fs::write(temp.path().join("nested/sunrise-data.bin"), b"cache").unwrap();
        assert_ne!(hex(tree(temp.path(), true).unwrap().unwrap()), GOLDEN);
    }

    #[test]
    fn a_missing_root_is_none_and_too_deep_a_tree_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(tree(&temp.path().join("absent"), false), Ok(None));
        let mut deep = temp.path().to_path_buf();
        for _ in 0..66 {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        for workers in [1, 2] {
            assert!(tree_with_workers(temp.path(), false, workers, None).is_err());
        }
    }

    #[test]
    fn a_stopped_attempt_hashes_nothing() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        let stop = Cancellation::default();
        stop.stop();
        let error = tree_with_workers(temp.path(), false, 2, Some(&stop)).unwrap_err();
        assert_eq!(Some(error), stop.check().err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_the_middle_of_the_tree_is_refused_by_every_worker_count() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        let link = temp.path().join("nested/deep/link.txt");
        std::os::unix::fs::symlink(temp.path().join("Alpha.txt"), &link).unwrap();
        let expected = at(&link, io::ErrorKind::InvalidData.into());
        for workers in [1, 2] {
            assert_eq!(
                tree_with_workers(temp.path(), false, workers, None),
                Err(expected.clone())
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_in_the_middle_of_the_tree_is_an_error_not_a_hang() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        let locked = temp.path().join("nested/a/b/file.txt");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o0)).unwrap();
        if fs::File::open(&locked).is_ok() {
            return; // Running as a user the mode does not bind.
        }
        for workers in [1, 2] {
            let error = tree_with_workers(temp.path(), false, workers, None).unwrap_err();
            assert!(error.starts_with(&locked.display().to_string()), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_linked_file_is_hashed_as_it_was_before_the_pool() {
        let temp = tempfile::tempdir().unwrap();
        fixture(temp.path());
        let before = tree(temp.path(), false).unwrap().unwrap();
        fs::remove_file(temp.path().join("nested/empty.txt")).unwrap();
        fs::hard_link(
            temp.path().join("beta.txt"),
            temp.path().join("nested/empty.txt"),
        )
        .unwrap();
        assert_eq!(tree(temp.path(), false).unwrap().unwrap(), before);
    }
}
