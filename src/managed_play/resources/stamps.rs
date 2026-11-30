//! Per-file stamp manifest stored beside a sealed snapshot's `resources/`
//! (`(size, mtime, sha256)`, plus Unix `(ino, ctime)`).
use super::super::{
    artifact::{self, FileStamp, StampCache, StampEntry},
    plain_file,
};
use crate::native_mods::Cancellation;
use sha2::Sha256;
use std::{
    collections::HashMap,
    fs,
    io::{self, BufWriter, Write as _},
    path::Path,
};

pub(super) const FILE: &str = "stamps.tsv";
#[cfg(unix)]
pub(super) const VERSION: &str = "v2-unix";
#[cfg(not(unix))]
pub(super) const VERSION: &str = "v2";

pub(super) fn read(path: &Path, expected_primary: [u8; 32]) -> Option<StampCache> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || !plain_file(&meta) {
        return None;
    }
    let stamps_mtime = artifact::mtime_of(&meta)?;
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    let mut header_parts = header.split('\t');
    let version = header_parts.next()?;
    let primary = parse_hex(header_parts.next()?)?;
    let expected_count: usize = header_parts.next()?.parse().ok()?;
    if version != VERSION || header_parts.next().is_some() || primary != expected_primary {
        return None;
    }
    let mut entries = HashMap::with_capacity(expected_count.min(65_536));
    for line in lines {
        let mut parts = line.split('\t');
        let sha256 = parse_hex(parts.next()?)?;
        let size: u64 = parts.next()?.parse().ok()?;
        let mtime_secs: i64 = parts.next()?.parse().ok()?;
        let mtime_nanos: u32 = parts.next()?.parse().ok()?;
        #[cfg(unix)]
        let ino: u64 = parts.next()?.parse().ok()?;
        #[cfg(unix)]
        let ctime_secs: i64 = parts.next()?.parse().ok()?;
        #[cfg(unix)]
        let ctime_nanos: u32 = parts.next()?.parse().ok()?;
        let rel_path = parts.next()?;
        #[cfg(unix)]
        if ctime_nanos >= 1_000_000_000 {
            return None;
        }
        if parts.next().is_some() || mtime_nanos >= 1_000_000_000 || rel_path.is_empty() {
            return None;
        }
        let entry = StampEntry {
            size,
            mtime_secs,
            mtime_nanos,
            #[cfg(unix)]
            ino,
            #[cfg(unix)]
            ctime_secs,
            #[cfg(unix)]
            ctime_nanos,
            sha256,
        };
        if entries.insert(rel_path.to_owned(), entry).is_some() {
            return None;
        }
    }
    if entries.len() != expected_count {
        return None;
    }
    Some(StampCache {
        stamps_mtime,
        entries,
    })
}

pub(super) fn write(path: &Path, primary: [u8; 32], stamps: &[FileStamp]) -> io::Result<()> {
    let mut sorted: Vec<&FileStamp> = stamps.iter().collect();
    sorted.sort_unstable_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let staged = tempfile::NamedTempFile::new_in(path.parent().expect("snapshot directory"))?;
    {
        let mut writer = BufWriter::new(&staged);
        writeln!(writer, "{VERSION}\t{}\t{}", hex(primary), sorted.len())?;
        for stamp in sorted {
            #[cfg(unix)]
            writeln!(
                writer,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                hex(stamp.sha256),
                stamp.size,
                stamp.mtime_secs,
                stamp.mtime_nanos,
                stamp.ino,
                stamp.ctime_secs,
                stamp.ctime_nanos,
                stamp.rel_path,
            )?;
            #[cfg(not(unix))]
            writeln!(
                writer,
                "{}\t{}\t{}\t{}\t{}",
                hex(stamp.sha256),
                stamp.size,
                stamp.mtime_secs,
                stamp.mtime_nanos,
                stamp.rel_path,
            )?;
        }
        writer.flush()?;
    }
    staged.persist(path).map(|_| ()).map_err(|e| e.error)
}

/// Pair the copied files' final metadata in `resources` with the SHA-256 digests hashed
/// from `source` during seal, returning `None` if the copied tree does not match `source`.
pub(super) fn from_copied(
    resources: &Path,
    source: &[FileStamp],
    stop: Option<&Cancellation>,
) -> Option<Vec<FileStamp>> {
    let walked = artifact::walk_resources(resources, stop)?;
    if walked.len() != source.len() {
        return None;
    }
    let by_path: HashMap<&str, (u64, [u8; 32])> = source
        .iter()
        .map(|stamp| (stamp.rel_path.as_str(), (stamp.size, stamp.sha256)))
        .collect();
    let mut copied = Vec::with_capacity(walked.len());
    for file in walked {
        let rel_path = file.rel_path?;
        let (mtime_secs, mtime_nanos) = file.mtime?;
        #[cfg(unix)]
        let (ctime_secs, ctime_nanos) = file.ctime?;
        let &(source_size, sha256) = by_path.get(rel_path.as_str())?;
        if file.size != source_size {
            return None;
        }
        copied.push(FileStamp {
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
        });
    }
    Some(copied)
}

fn hex(digest: [u8; 32]) -> String {
    format!("{:x}", sha2::digest::Output::<Sha256>::from(digest))
}

fn parse_hex(text: &str) -> Option<[u8; 32]> {
    let (chunks, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || chunks.len() != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(chunks) {
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
