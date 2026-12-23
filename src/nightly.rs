//! The rolling Nightly channel, alongside Stable. The game repository publishes it as `nightly`;
//! each build installs under its own `nightly-<date>-<commit>` name after version-bound signature
//! verification. Updating that channel is explicit; an exact profile pin remains exact.
use crate::backend::{self, Release};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
pub use sunrise_launcher_domain::date_of;
use sunrise_launcher_domain::nightly::is_date;
use sunrise_launcher_domain::GameLine;
use sunrise_launcher_release_verify::{
    is_nightly, nightly_version, parse_build, parse_nightly_tag, Channel, NIGHTLY,
};

/// The version a nightly installs as from its title, else its publication date.
pub fn version_of(release: &Release) -> String {
    let published = if release.published_at.is_empty() {
        release.date.as_str()
    } else {
        release.published_at.as_str()
    };
    let version = nightly_version(&release.name, published);
    if let Some(mc) = parse_nightly_tag(&release.tag)
        .filter(|n| n.date.is_none())
        .and_then(|n| n.game)
    {
        let fallback = published.get(..10).unwrap_or(published);
        let legacy_dated_title = release.name.strip_prefix("Nightly ").is_some_and(|rest| {
            let head = rest.split(" · ").next().unwrap_or_default();
            is_date(head)
        });
        if !legacy_dated_title && version == format!("{NIGHTLY}-{fallback}") {
            return format!("{NIGHTLY}-{mc}-{fallback}");
        }
    }
    version
}

/// The localized name of a dated Nightly, such as "Nightly · Nov 20".
pub fn display_name(tag: &str) -> Option<String> {
    let date = date_of(tag)?;
    Some(crate::i18n::trf(
        "{channel} · {version}",
        &[
            ("channel", crate::i18n::tr("Nightly")),
            ("version", &day(date)),
        ],
    ))
}

/// A day as players read it, "Nov 1", from `2026-11-01`; anything else as it is.
pub fn day(date: &str) -> String {
    use crate::i18n::trf;
    let day = date
        .get(8..10)
        .map(|d| d.trim_start_matches('0').to_string())
        .unwrap_or_default();
    let args = [("day", day.as_str())];
    match date.get(5..7) {
        Some("01") => trf("Jan {day}", &args),
        Some("02") => trf("Feb {day}", &args),
        Some("03") => trf("Mar {day}", &args),
        Some("04") => trf("Apr {day}", &args),
        Some("05") => trf("May {day}", &args),
        Some("06") => trf("Jun {day}", &args),
        Some("07") => trf("Jul {day}", &args),
        Some("08") => trf("Aug {day}", &args),
        Some("09") => trf("Sep {day}", &args),
        Some("10") => trf("Oct {day}", &args),
        Some("11") => trf("Nov {day}", &args),
        Some("12") => trf("Dec {day}", &args),
        _ => date.to_string(),
    }
}

/// The Nightlies of the last release list read that share their day with another, and the time
/// (`HH:MM` UTC) each came out: [`same_day_time`] reads it for every screen that names a version.
static SAME_DAY: std::sync::RwLock<Vec<(String, String)>> = std::sync::RwLock::new(Vec::new());
/// Full RFC 3339 publication timestamps seen for rolling Nightlies, kept even after the rolling
/// tag rotates to a newer build so same-day updates compare full timestamps.
static PUBLISHED: std::sync::RwLock<Vec<(String, String)>> = std::sync::RwLock::new(Vec::new());

const CURRENT_INSTALL: &str = ".nightly-current";
const FAILED_INSTALL_RECEIPT: &str = ".nightly-receipt-failed";
const RECEIPT_LIMIT: u64 = 80;

fn line_of(tag: &str) -> GameLine {
    GameLine::of_tag(tag).unwrap_or_default()
}

fn is_legacy_line(line: &GameLine) -> bool {
    line.as_str() == GameLine::LEGACY
}

fn current_receipt_name(line: &GameLine) -> String {
    format!("{CURRENT_INSTALL}-{}", line.as_str())
}

fn failed_receipt_name(line: &GameLine) -> String {
    format!("{FAILED_INSTALL_RECEIPT}-{}", line.as_str())
}

/// Record the verified rolling build, independently of the global or profile selection.
pub(crate) fn record_current(versions: &Path, tag: &str) -> std::io::Result<()> {
    let line = line_of(tag);
    if is_legacy_line(&line) {
        write_receipt(versions, CURRENT_INSTALL, tag)?;
        let _ = fs::remove_file(versions.join(current_receipt_name(&line)));
        let _ = fs::remove_file(versions.join(FAILED_INSTALL_RECEIPT));
        let _ = fs::remove_file(versions.join(failed_receipt_name(&line)));
    } else {
        write_receipt(versions, &current_receipt_name(&line), tag)?;
        let _ = fs::remove_file(versions.join(failed_receipt_name(&line)));
    }
    Ok(())
}

pub(crate) fn has_current_receipt(versions: &Path, tag: &str) -> bool {
    let line = line_of(tag);
    if is_legacy_line(&line) {
        receipt_matches(&versions.join(CURRENT_INSTALL), tag)
    } else {
        receipt_matches(&versions.join(current_receipt_name(&line)), tag)
    }
}

fn read_receipt(path: &Path, line: &GameLine) -> Option<String> {
    use std::io::Read as _;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || crate::native_cache::linked(&meta) {
        return None;
    }
    let mut tag = String::new();
    // Versioned Nightly tags with a full 40-char commit stay well within 80 bytes.
    fs::File::open(path)
        .ok()?
        .take(RECEIPT_LIMIT)
        .read_to_string(&mut tag)
        .ok()?;
    parse_build(Channel::Nightly, &tag)
        .is_some_and(|build| build.game_line() == line.as_str())
        .then_some(tag)
}

/// Returns the current rolling Nightly receipt for `line`, using `.nightly-current` on 26.3
/// (falling back to `.nightly-current-26.3` only when `.nightly-current` is absent).
pub fn current_receipt_for_line(versions: &Path, line: &GameLine) -> Option<String> {
    if is_legacy_line(line) {
        let legacy = versions.join(CURRENT_INSTALL);
        match fs::symlink_metadata(&legacy) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                read_receipt(&versions.join(current_receipt_name(line)), line)
            }
            _ => read_receipt(&legacy, line),
        }
    } else {
        read_receipt(&versions.join(current_receipt_name(line)), line)
    }
}

/// The record a live retry saw on the legacy 26.3 line.
pub fn current_receipt(versions: &Path) -> Option<String> {
    current_receipt_for_line(versions, &GameLine::legacy())
}

pub(crate) fn failed_install_receipt(versions: &Path, tag: &str) -> bool {
    let line = line_of(tag);
    let name = if is_legacy_line(&line) {
        FAILED_INSTALL_RECEIPT.to_owned()
    } else {
        failed_receipt_name(&line)
    };
    receipt_matches(&versions.join(name), tag)
}

fn receipt_matches(path: &Path, tag: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| {
        meta.is_file() && !crate::native_cache::linked(&meta) && meta.len() == tag.len() as u64
    }) && fs::read(path).is_ok_and(|bytes| bytes == tag.as_bytes())
}

pub(crate) fn remember_install_receipt_failure(versions: &Path, tag: &str) {
    let line = line_of(tag);
    let name = if is_legacy_line(&line) {
        FAILED_INSTALL_RECEIPT.to_owned()
    } else {
        failed_receipt_name(&line)
    };
    let _ = write_receipt(versions, &name, tag);
}

fn write_receipt(versions: &Path, name: &str, tag: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut part = tempfile::NamedTempFile::new_in(versions)?;
    part.write_all(tag.as_bytes())?;
    part.persist(versions.join(name))?;
    Ok(())
}

/// Newest identifiable installed Nightly on `line` without ordering commit hashes.
pub fn known_install_for_line<'a>(
    versions: &Path,
    line: &GameLine,
    installed: &'a [String],
    selected: Option<&'a String>,
) -> Option<&'a String> {
    known_install_on_line(versions, line, installed, selected.map(String::as_str))
}

/// Newest identifiable installed Nightly per game line without ordering commit hashes.
pub fn known_installs_by_line(
    versions: &Path,
    installed: &[String],
    selected: Option<&str>,
) -> BTreeMap<GameLine, String> {
    let mut lines = BTreeSet::new();
    for tag in installed {
        if date_of(tag).is_some() {
            if let Some(line) = GameLine::of_tag(tag) {
                lines.insert(line);
            }
        }
    }
    let mut by_line = BTreeMap::new();
    for line in lines {
        if let Some(tag) = known_install_on_line(versions, &line, installed, selected) {
            by_line.insert(line, tag.clone());
        }
    }
    by_line
}

/// The newest installed Nightly we can identify without assuming that commit hashes are ordered.
pub(crate) fn known_install<'a>(
    versions: &Path,
    installed: &'a [String],
    selected: Option<&str>,
) -> Option<&'a String> {
    let line = selected
        .filter(|tag| date_of(tag).is_some())
        .and_then(GameLine::of_tag)
        .or_else(|| {
            installed
                .iter()
                .find(|tag| date_of(tag).is_some())
                .and_then(|tag| GameLine::of_tag(tag))
        })?;
    known_install_on_line(versions, &line, installed, selected)
}

fn known_install_on_line<'a>(
    versions: &Path,
    line: &GameLine,
    installed: &'a [String],
    selected: Option<&str>,
) -> Option<&'a String> {
    let mut nightlies = installed.iter().filter_map(|tag| {
        let date = date_of(tag)?;
        (GameLine::of_tag(tag).as_ref() == Some(line)).then_some((date, tag))
    });
    let (newest_date, first) = nightlies.next()?;
    let mut same_day = nightlies.take_while(|(date, _)| *date == newest_date);
    let Some((_, second)) = same_day.next() else {
        return Some(first);
    };
    let candidates: Vec<_> = [first, second]
        .into_iter()
        .chain(same_day.map(|(_, tag)| tag))
        .collect();
    if let Some(current) = current_receipt_for_line(versions, line) {
        if let Some(tag) = candidates.iter().copied().find(|tag| **tag == current) {
            return Some(tag);
        }
    }
    let mut stamped: Vec<_> = candidates
        .iter()
        .map(|tag| {
            let published =
                fs::read_to_string(versions.join(tag).join(INSTALLED_PUBLISHED)).ok()?;
            Some((
                chrono::DateTime::parse_from_rfc3339(published.trim()).ok()?,
                *tag,
            ))
        })
        .collect::<Option<_>>()
        .unwrap_or_default();
    stamped.sort_unstable_by_key(|(time, _)| *time);
    if let [.., (prior, _), (latest, tag)] = stamped.as_slice() {
        if latest > prior {
            return Some(tag);
        }
    }
    let mut timed: Vec<_> = candidates
        .iter()
        .map(|tag| {
            let time = fs::read_to_string(versions.join(tag).join(INSTALLED_TIME)).ok()?;
            Some((
                chrono::NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?,
                *tag,
            ))
        })
        .collect::<Option<_>>()
        .unwrap_or_default();
    timed.sort_unstable_by_key(|(time, _)| *time);
    if let [.., (prior, _), (latest, tag)] = timed.as_slice() {
        if latest > prior {
            return Some(tag);
        }
    }
    candidates
        .into_iter()
        .find(|tag| Some(tag.as_str()) == selected)
}

/// The publication time kept beside an installed Nightly so it survives a launcher restart.
pub(crate) const INSTALLED_TIME: &str = ".nightly-time";
/// The full RFC 3339 publication timestamp kept beside an installed Nightly.
pub(crate) const INSTALLED_PUBLISHED: &str = ".nightly-published";

/// Keeps the publication time that came with an installed Nightly.
pub(crate) fn record_install_time(dir: &Path, release: &Release) -> std::io::Result<()> {
    if release.nightly.as_deref().is_some_and(is_nightly) {
        if !release.time.is_empty() {
            fs::write(dir.join(INSTALLED_TIME), &release.time)?;
        }
        if !release.published_at.is_empty() {
            fs::write(dir.join(INSTALLED_PUBLISHED), &release.published_at)?;
        }
    }
    Ok(())
}

/// Publication times saved beside installed Nightlies, including ones no longer in the release
/// list after a restart.
fn installed_times() -> Vec<(String, String)> {
    installed_field(INSTALLED_TIME)
}

fn installed_published() -> Vec<(String, String)> {
    installed_field(INSTALLED_PUBLISHED)
}

fn installed_field(file: &str) -> Vec<(String, String)> {
    backend::installed()
        .into_iter()
        .filter_map(|tag| {
            date_of(&tag)?;
            let value = fs::read_to_string(backend::version_dir(&tag).join(file))
                .ok()?
                .trim()
                .to_owned();
            (!value.is_empty()).then_some((tag, value))
        })
        .collect()
}

/// Keeps, from the release list `releases`, when each Nightly that shares its day with another
/// came out, so every name of it says its time. A Nightly the list no longer has (older than a
/// week, say) keeps the time it was seen with, and still counts toward its day.
pub fn note_published(releases: &[Release]) {
    let installed = installed_times();
    let mut kept = SAME_DAY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *kept = same_day_times(&kept, releases, &installed);
    let installed_full = installed_published();
    let mut full = PUBLISHED
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *full = merge_published(&full, releases, &installed_full);
}

/// A scoped table of full RFC 3339 publication timestamps seen for rolling Nightlies, preserving
/// earlier builds' timestamps when the rolling `nightly` tag rotates.
#[derive(Default)]
pub struct PublishedTimestamps(Vec<(String, String)>);

impl PublishedTimestamps {
    pub fn note(&mut self, releases: &[Release]) {
        self.0 = merge_published(&self.0, releases, &[]);
    }

    pub fn get(&self, version: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(tag, _)| tag == version)
            .map(|(_, published)| published.clone())
    }
}

fn merge_published(
    kept: &[(String, String)],
    releases: &[Release],
    installed: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = releases
        .iter()
        .filter(|r| r.nightly.as_deref().is_some_and(is_nightly) && !r.published_at.is_empty())
        .map(|r| (r.tag.clone(), r.published_at.clone()))
        .collect();
    for (tag, published) in kept.iter().chain(installed) {
        if !published.is_empty()
            && date_of(tag).is_some()
            && out.iter().all(|(existing, _)| existing != tag)
        {
            out.push((tag.clone(), published.clone()));
        }
    }
    out
}

/// Full RFC 3339 publication timestamp seen or saved for Nightly `version`, when known.
pub fn published_at(version: &str) -> Option<String> {
    if let Some(found) = PUBLISHED
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(tag, _)| tag == version)
        .map(|(_, published)| published.clone())
    {
        return Some(found);
    }
    date_of(version)?;
    let saved = fs::read_to_string(backend::version_dir(version).join(INSTALLED_PUBLISHED))
        .ok()?
        .trim()
        .to_owned();
    (!saved.is_empty()).then_some(saved)
}

/// Rebuilds the same-day table from the current releases, process-local history, and times saved
/// with installed Nightlies.
fn same_day_times(
    kept: &[(String, String)],
    releases: &[Release],
    installed: &[(String, String)],
) -> Vec<(String, String)> {
    let mut known: Vec<(&str, Option<GameLine>, &str, &str)> = releases
        .iter()
        .filter(|r| r.nightly.as_deref().is_some_and(is_nightly))
        .map(|r| {
            (
                r.tag.as_str(),
                GameLine::of_tag(&r.tag),
                r.date.as_str(),
                r.time.as_str(),
            )
        })
        .collect();
    for (tag, time) in kept.iter().chain(installed) {
        if let Some(date) = date_of(tag).filter(|_| known.iter().all(|(t, ..)| t != tag)) {
            known.push((tag, GameLine::of_tag(tag), date, time));
        }
    }
    known
        .iter()
        .filter(|(_, line, date, time)| {
            !time.is_empty()
                && known
                    .iter()
                    .filter(|(_, other_line, d, _)| other_line == line && d == date)
                    .count()
                    > 1
        })
        .map(|(tag, _, _, time)| (tag.to_string(), time.to_string()))
        .collect()
}

/// When Nightly `version` came out, `HH:MM` UTC, if another came out the same day.
pub fn same_day_time(version: &str) -> Option<String> {
    SAME_DAY
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(tag, _)| tag == version)
        .map(|(_, time)| time.clone())
}

/// A Nightly described as an update, "the Nov 13 update" for `nightly-2026-11-13` (with
/// or without its commit), with its time when another came out that day ("the Nov 13, 07:22 UTC
/// update"); None for anything that is not one.
pub fn update_name(version: &str) -> Option<String> {
    let date = date_of(version)?;
    Some(match same_day_time(version) {
        Some(time) => crate::i18n::trf(
            "the {day}, {time} UTC update",
            &[("day", &day(date)), ("time", &time)],
        ),
        None => crate::i18n::trf("the {day} update", &[("day", &day(date))]),
    })
}

/// A full 40-character commit as a player reads it, `b1ff51d9e…`; anything else as it is.
pub fn short_commit(version: &str) -> String {
    if version.len() == 40 && version.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("{}…", version.get(..9).unwrap_or(version))
    } else {
        version.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(name: &str, date: &str) -> Release {
        Release {
            tag: NIGHTLY.into(),
            name: name.into(),
            body: String::new(),
            date: date.into(),
            time: String::new(),
            published_at: String::new(),
            asset: Some(("https://example/sunrise.zip".into(), 1)),
            prerelease: true,
            nightly: None,
            target_commitish: None,
            indexed: None,
        }
    }

    fn nightly_release(version: &str, date: &str, time: &str) -> Release {
        Release {
            tag: version.into(),
            time: time.into(),
            nightly: Some(NIGHTLY.into()),
            ..release("", date)
        }
    }

    #[test]
    fn a_nightly_installs_under_its_date_and_commit() {
        let r = release("Nightly 2026-10-28 · 0c02067", "2026-10-28");
        assert_eq!(version_of(&r), "nightly-2026-10-28-0c02067");
        let untitled = release("Something else", "2026-10-29");
        assert_eq!(version_of(&untitled), "nightly-2026-10-29");
        assert_eq!(date_of(&version_of(&r)), Some("2026-10-28"));
        assert_eq!(date_of("v0.2.95"), None);
        assert_eq!(date_of("nightly"), None);
        assert!(sunrise_launcher_release_verify::is_nightly(&version_of(&r)));
    }

    #[test]
    fn two_nightlies_of_one_day_are_named_with_their_times() {
        let nightly = |version: &str, date: &str, time: &str| Release {
            tag: version.into(),
            time: time.into(),
            nightly: Some(NIGHTLY.into()),
            ..release("", date)
        };
        note_published(&[
            nightly("nightly-2031-03-04-bbbbbbb", "2031-03-04", "18:05"),
            nightly("nightly-2031-03-04-aaaaaaa", "2031-03-04", "07:22"),
            nightly("nightly-2031-03-03-ccccccc", "2031-03-03", "09:00"),
        ]);
        let late = update_name("nightly-2031-03-04-bbbbbbb").unwrap();
        let early = update_name("nightly-2031-03-04-aaaaaaa").unwrap();
        assert_ne!(late, early);
        assert!(
            late.contains("18:05") && early.contains("07:22"),
            "{late} / {early}"
        );
        // Alone on its day, a Nightly keeps its day's name.
        assert_eq!(
            update_name("nightly-2031-03-03-ccccccc"),
            update_name("nightly-2031-03-03")
        );
    }

    #[test]
    fn a_nightly_the_list_no_longer_has_keeps_its_time() {
        let nightly = |version: &str, time: &str| Release {
            tag: version.into(),
            time: time.into(),
            nightly: Some(NIGHTLY.into()),
            ..release("", "2032-05-06")
        };
        let late = nightly("nightly-2032-05-06-bbbbbbb", "18:05");
        note_published(&[late.clone(), nightly("nightly-2032-05-06-aaaaaaa", "07:22")]);
        // A later list without the earlier build: both still read apart.
        note_published(&[late]);
        assert_eq!(
            same_day_time("nightly-2032-05-06-aaaaaaa").as_deref(),
            Some("07:22")
        );
        assert_eq!(
            same_day_time("nightly-2032-05-06-bbbbbbb").as_deref(),
            Some("18:05")
        );
    }

    #[test]
    fn an_installed_nightly_keeps_its_time_after_restart() {
        let current = nightly_release("nightly-2033-06-07-bbbbbbb", "2033-06-07", "18:05");
        let installed = [("nightly-2033-06-07-aaaaaaa".to_owned(), "07:22".to_owned())];
        let table = same_day_times(&[], &[current], &installed);
        assert_eq!(
            table
                .iter()
                .find(|(tag, _)| tag == "nightly-2033-06-07-aaaaaaa")
                .map(|(_, time)| time.as_str()),
            Some("07:22")
        );
        assert_eq!(
            table
                .iter()
                .find(|(tag, _)| tag == "nightly-2033-06-07-bbbbbbb")
                .map(|(_, time)| time.as_str()),
            Some("18:05")
        );
    }

    #[test]
    fn a_current_already_installed_nightly_stays_current_after_going_offline() {
        use crate::instances::Channel::Nightly;
        use std::process::Command;
        const ACTOR: &str = "SUNRISE_TEST_ACCEPT_ALREADY_INSTALLED_NIGHTLY";
        if std::env::var_os(ACTOR).is_none() {
            let root = tempfile::tempdir().unwrap();
            assert!(Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "nightly::tests::a_current_already_installed_nightly_stays_current_after_going_offline"])
                .env(ACTOR, "1")
                .env("SUNRISE_LAUNCHER_HOME", root.path().join("launcher"))
                .env("SUNRISE_HOME", root.path().join("game"))
                .status().unwrap().success());
            return;
        }
        let data = backend::data_dir();
        let versions = data.join("versions");
        let old = "nightly-2033-06-07-bbbbbbb".to_owned();
        let current = "nightly-2033-06-07-aaaaaaa".to_owned();
        let catalogue = [nightly_release(&current, "2033-06-07", "11:05")];
        for tag in [&old, &current] {
            let dir = backend::version_dir(tag);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(INSTALLED_TIME), "11:05").unwrap();
            fs::write(dir.join(".installed"), "").unwrap();
        }
        fs::write(
            data.join("settings.json"),
            serde_json::json!({"selected": old}).to_string(),
        )
        .unwrap();
        let profile = crate::instances::selection().unwrap();
        assert_eq!(profile.channel, Nightly);
        assert_eq!(
            profile.resolve_version(None).unwrap(),
            old,
            "pre-receipt saved choice"
        );
        assert!(!versions.join(CURRENT_INSTALL).exists());
        let (installed, known) = backend::play_installations(Some(&old));
        let online = crate::instances::play_target(
            profile.channel,
            &catalogue,
            &installed,
            known.as_ref(),
            Some(&old),
        )
        .unwrap();
        assert_eq!(online, &current);
        backend::note_play_catalogue(&catalogue).unwrap();
        assert_eq!(
            fs::read_to_string(versions.join(CURRENT_INSTALL)).unwrap(),
            current
        );
        assert_eq!(&profile.resolve_version(None).unwrap(), online);
        let next_day = "nightly-2033-06-08-ccccccc";
        fs::create_dir(backend::version_dir(next_day)).unwrap();
        fs::write(backend::version_dir(next_day).join(".installed"), "").unwrap();
        record_current(&versions, next_day).unwrap();
        backend::note_play_catalogue(&catalogue).unwrap();
        assert_eq!(
            fs::read_to_string(versions.join(CURRENT_INSTALL)).unwrap(),
            next_day
        );
    }

    #[test]
    fn an_installed_nightly_records_its_publication_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut release = nightly_release("nightly-2033-06-07-bbbbbbb", "2033-06-07", "18:05");
        release.published_at = "2033-06-07T18:05:42Z".into();
        record_install_time(dir.path(), &release).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(INSTALLED_TIME)).unwrap(),
            "18:05"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(INSTALLED_PUBLISHED)).unwrap(),
            "2033-06-07T18:05:42Z"
        );
    }

    #[test]
    fn a_rotated_nightly_keeps_its_full_publication_timestamp() {
        let mut early = nightly_release("nightly-2034-07-08-aaaaaaa", "2034-07-08", "12:30");
        early.published_at = "2034-07-08T12:30:10Z".into();
        let mut late = nightly_release("nightly-2034-07-08-bbbbbbb", "2034-07-08", "12:30");
        late.published_at = "2034-07-08T12:30:45Z".into();
        note_published(&[early]);
        note_published(&[late]);
        assert_eq!(
            published_at("nightly-2034-07-08-aaaaaaa").as_deref(),
            Some("2034-07-08T12:30:10Z")
        );
        assert_eq!(
            published_at("nightly-2034-07-08-bbbbbbb").as_deref(),
            Some("2034-07-08T12:30:45Z")
        );
    }

    #[test]
    fn a_full_commit_reads_as_nine_characters() {
        let full = "b1ff51d9e0123456789abcdef0123456789abcde";
        assert_eq!(short_commit(full), "b1ff51d9e…");
        assert_eq!(short_commit("v0.2.97"), "v0.2.97");
    }

    #[test]
    fn local_published_table_preserves_timestamps_across_nightly_rotation() {
        let mut early = nightly_release("nightly-2035-08-09-aaaaaaa", "2035-08-09", "12:30");
        early.published_at = "2035-08-09T12:30:10Z".into();
        let mut late = nightly_release("nightly-2035-08-09-bbbbbbb", "2035-08-09", "12:30");
        late.published_at = "2035-08-09T12:30:45Z".into();
        let mut table = PublishedTimestamps::default();
        table.note(&[early]);
        table.note(&[late]);
        assert_eq!(
            table.get("nightly-2035-08-09-aaaaaaa").as_deref(),
            Some("2035-08-09T12:30:10Z")
        );
        assert_eq!(
            table.get("nightly-2035-08-09-bbbbbbb").as_deref(),
            Some("2035-08-09T12:30:45Z")
        );
    }

    #[test]
    fn version_of_handles_versioned_nightlies_and_untitled_fallback() {
        let mut r264 = release("Nightly 26.4 2026-12-20 · 1a2b3c4", "2026-12-20");
        r264.tag = "nightly-26.4".into();
        assert_eq!(version_of(&r264), "nightly-26.4-2026-12-20-1a2b3c4");
        let mut r2641 = release("Nightly 26.4.1 2026-12-20 · 2b3c4d5", "");
        r2641.tag = "nightly-26.4.1".into();
        r2641.published_at = "2026-12-20T05:00:00Z".into();
        assert_eq!(version_of(&r2641), "nightly-26.4.1-2026-12-20-2b3c4d5");
        let mut untitled = release("Unrecognized", "2026-12-20");
        untitled.tag = "nightly-26.4".into();
        assert_eq!(version_of(&untitled), "nightly-26.4-2026-12-20");
        let mut legacy_title = release("Nightly 2026-12-20 · 1a2b3c4", "2026-12-20");
        legacy_title.tag = "nightly-26.4".into();
        assert_eq!(version_of(&legacy_title), "nightly-2026-12-20-1a2b3c4");
    }

    #[test]
    fn per_line_nightly_receipts_stay_isolated_and_migrate_legacy_26_3() {
        let dir = tempfile::tempdir().unwrap();
        let versions = dir.path();
        let l263 = GameLine::parse("26.3").unwrap();
        let l264 = GameLine::parse("26.4").unwrap();
        let l2641 = GameLine::parse("26.4.1").unwrap();
        let b263 = "nightly-2026-12-20-0c02067";
        let b264 = "nightly-26.4-2026-12-20-1a2b3c4";
        let b2641_full = format!("nightly-26.4.1-2026-12-20-{}", "2".repeat(40));

        // Legacy `.nightly-current` is read on 26.3 without polluting 26.4 or 26.4.1.
        fs::write(versions.join(CURRENT_INSTALL), b263).unwrap();
        assert_eq!(
            current_receipt_for_line(versions, &l263).as_deref(),
            Some(b263)
        );
        assert_eq!(current_receipt(versions).as_deref(), Some(b263));
        assert_eq!(current_receipt_for_line(versions, &l264), None);
        assert_eq!(current_receipt_for_line(versions, &l2641), None);

        // Recording 26.4 and 26.4.1 never touches legacy `.nightly-current` or 26.3.
        record_current(versions, b264).unwrap();
        record_current(versions, &b2641_full).unwrap();
        assert_eq!(
            fs::read_to_string(versions.join(CURRENT_INSTALL)).unwrap(),
            b263
        );
        assert_eq!(
            current_receipt_for_line(versions, &l263).as_deref(),
            Some(b263)
        );
        assert_eq!(
            current_receipt_for_line(versions, &l264).as_deref(),
            Some(b264)
        );
        assert_eq!(
            current_receipt_for_line(versions, &l2641).as_deref(),
            Some(b2641_full.as_str())
        );
        assert!(has_current_receipt(versions, b264));
        assert!(has_current_receipt(versions, &b2641_full));

        // Recording 26.3 writes canonical `.nightly-current` and removes stale per-line/failure files.
        fs::write(versions.join(".nightly-current-26.3"), b263).unwrap();
        fs::write(versions.join(FAILED_INSTALL_RECEIPT), b263).unwrap();
        fs::write(versions.join(".nightly-receipt-failed-26.3"), b263).unwrap();
        let b263_next = "nightly-26.3-2026-12-20-1111111";
        record_current(versions, b263_next).unwrap();
        assert_eq!(
            fs::read_to_string(versions.join(CURRENT_INSTALL)).unwrap(),
            b263_next
        );
        assert!(!versions.join(".nightly-current-26.3").exists());
        assert!(!versions.join(FAILED_INSTALL_RECEIPT).exists());
        assert!(!versions.join(".nightly-receipt-failed-26.3").exists());
        assert_eq!(
            current_receipt_for_line(versions, &l263).as_deref(),
            Some(b263_next)
        );
        assert_eq!(
            current_receipt_for_line(versions, &l264).as_deref(),
            Some(b264)
        );

        // When `.nightly-current` is absent on 26.3, read falls back to `.nightly-current-26.3`.
        let fallback_dir = tempfile::tempdir().unwrap();
        fs::write(fallback_dir.path().join(".nightly-current-26.3"), b263).unwrap();
        assert_eq!(
            current_receipt_for_line(fallback_dir.path(), &l263).as_deref(),
            Some(b263)
        );
        // An unreadable `.nightly-current` does not fall back to `.nightly-current-26.3`.
        fs::create_dir(fallback_dir.path().join(CURRENT_INSTALL)).unwrap();
        assert_eq!(current_receipt_for_line(fallback_dir.path(), &l263), None);

        // Failure receipts stay isolated to `.nightly-receipt-failed` on 26.3 and per-line otherwise.
        remember_install_receipt_failure(versions, b263_next);
        assert!(versions.join(FAILED_INSTALL_RECEIPT).is_file());
        assert!(!versions.join(".nightly-receipt-failed-26.3").exists());
        assert!(failed_install_receipt(versions, b263_next));
        remember_install_receipt_failure(versions, b264);
        assert!(versions.join(".nightly-receipt-failed-26.4").is_file());
        assert!(failed_install_receipt(versions, b264));

        // `known_install_for_line` resolves same-day ties per line without cross-talk.
        let installed = vec![
            b263.to_owned(),
            b263_next.to_owned(),
            "nightly-26.4-2026-12-20-aaaaaaa".to_owned(),
            b264.to_owned(),
        ];
        assert_eq!(
            known_install_for_line(versions, &l263, &installed, None).map(String::as_str),
            Some(b263_next)
        );
        assert_eq!(
            known_install_for_line(versions, &l264, &installed, None).map(String::as_str),
            Some(b264)
        );
        assert_eq!(
            known_install_for_line(versions, &l2641, &installed, None),
            None
        );
    }

    #[test]
    fn known_installs_by_line_keeps_every_lines_nightly_when_another_line_is_selected() {
        let dir = tempfile::tempdir().unwrap();
        let versions = dir.path();
        let l263 = GameLine::parse("26.3").unwrap();
        let l264 = GameLine::parse("26.4").unwrap();
        let b263 = "nightly-2026-12-19-aaaaaaa".to_owned();
        let b264 = "nightly-26.4-2026-12-20-bbbbbbb".to_owned();
        let installed = vec![b264.clone(), b263.clone(), "26.4-0.1.0".to_owned()];

        let by_line = known_installs_by_line(versions, &installed, Some(&b264));
        assert_eq!(by_line.get(&l263), Some(&b263));
        assert_eq!(by_line.get(&l264), Some(&b264));
        assert_eq!(by_line.len(), 2);

        let b263_same_day = "nightly-2026-12-19-ccccccc".to_owned();
        record_current(versions, &b263_same_day).unwrap();
        let tied = vec![b264.clone(), b263.clone(), b263_same_day.clone()];
        let resolved = known_installs_by_line(versions, &tied, Some(&b264));
        assert_eq!(resolved.get(&l263), Some(&b263_same_day));
        assert_eq!(resolved.get(&l264), Some(&b264));
    }
}
