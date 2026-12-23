//! The list the sheet draws: installed builds first, then every downloadable one by channel and
//! month, and which row the arrow keys land on.
use super::*;

/// The line the Up or Down key lands on from line `from` (None: no row has the keyboard):
/// the nearest build in that direction that can be chosen, or none at the end of the list.
pub(super) fn next_row(
    lines: &[Line],
    from: Option<usize>,
    down: bool,
    usable: impl Fn(&Build) -> bool,
) -> Option<usize> {
    let ok = |n: &usize| matches!(&lines[*n], Line::Build(b) if usable(b));
    match (from, down) {
        (None, true) => (0..lines.len()).find(ok),
        (None, false) => (0..lines.len()).rev().find(ok),
        (Some(n), true) => (n + 1..lines.len()).find(ok),
        (Some(n), false) => (0..n.min(lines.len())).rev().find(ok),
    }
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Line {
    Head(String),
    Build(Build),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Build {
    pub(super) tag: String,
    /// "Nov 17", or a release's own name.
    pub(super) name: String,
    /// "Nightly · 0c02067", or a release's day.
    pub(super) about: String,
    pub(super) installed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum VersionAction {
    Download,
    Prepare,
    Choose,
}

pub(super) fn confirm_label(tag: &str, current: Option<&str>) -> String {
    if Some(tag) == current {
        tr("Keep this build").into()
    } else {
        trf("Switch to {build}", &[("build", &build_name(tag))])
    }
}

pub(super) fn version_action(
    installed: bool,
    prepared: impl FnOnce() -> bool,
    can_switch: bool,
) -> Option<VersionAction> {
    if !installed {
        Some(VersionAction::Download)
    } else if !prepared() {
        Some(VersionAction::Prepare)
    } else {
        can_switch.then_some(VersionAction::Choose)
    }
}

/// "November 2026" for `2026-11`.
fn month(year_month: &str) -> String {
    let (year, month) = year_month.split_once('-').unwrap_or((year_month, ""));
    let name = match month {
        "01" => tr("January"),
        "02" => tr("February"),
        "03" => tr("March"),
        "04" => tr("April"),
        "05" => tr("May"),
        "06" => tr("June"),
        "07" => tr("July"),
        "08" => tr("August"),
        "09" => tr("September"),
        "10" => tr("October"),
        "11" => tr("November"),
        "12" => tr("December"),
        _ => return year_month.to_owned(),
    };
    format!("{name} {year}")
}

fn build(tag: &str, day: &str, installed: bool) -> Build {
    Build {
        tag: tag.to_owned(),
        name: build_name(tag),
        about: crate::sheets::build_commit(tag)
            .map_or_else(|| day.to_owned(), sunrise_launcher::nightly::short_commit),
        installed,
    }
}

fn channel_rank(channel: Channel) -> u8 {
    match channel {
        Channel::Nightly => 0,
        Channel::Stable => 1,
        Channel::Dev => 2,
    }
}

fn channel_title(channel: Channel) -> &'static str {
    match channel {
        Channel::Nightly => tr("Nightly"),
        Channel::Stable => tr("Stable"),
        Channel::Dev => tr("Dev"),
    }
}

fn group_heading(line: Option<&instances::GameLine>, channel: Channel, year_month: &str) -> String {
    let title = channel_title(channel);
    let label = month(year_month);
    match line {
        Some(line) => trf(
            "{game} · {channel} · {month}",
            &[
                ("game", line.as_str()),
                ("channel", title),
                ("month", &label),
            ],
        ),
        None => trf(
            "{channel} · {month}",
            &[("channel", title), ("month", &label)],
        ),
    }
}

struct DownloadRow {
    line: Option<instances::GameLine>,
    channel: Channel,
    year_month: String,
    build: Build,
    order: usize,
}

fn downloadable_lines(
    releases: &[Release],
    installed: &[String],
    line_filter: Option<&instances::GameLine>,
    include_dev: bool,
    day_of: impl Fn(&str) -> String,
    wanted: impl Fn(&Build, &str) -> bool,
) -> Vec<Line> {
    let mut rows: Vec<DownloadRow> = Vec::new();
    for (order, r) in releases.iter().enumerate() {
        if r.asset.is_none() || installed.contains(&r.tag) {
            continue;
        }
        let Some(listed) = Channel::of_release(r) else {
            continue;
        };
        if listed == Channel::Dev && !include_dev {
            continue;
        }
        let release_line = r.game_line();
        if line_filter.is_some_and(|filter| release_line.as_ref() != Some(filter)) {
            continue;
        }
        let day = day_of(&r.tag);
        let b = build(&r.tag, &day, false);
        if !wanted(&b, &day) {
            continue;
        }
        let year_month = day.get(..7).unwrap_or(&day).to_owned();
        rows.push(DownloadRow {
            line: release_line,
            channel: listed,
            year_month,
            build: b,
            order,
        });
    }
    rows.sort_by(|a, b| {
        b.line
            .cmp(&a.line)
            .then_with(|| channel_rank(a.channel).cmp(&channel_rank(b.channel)))
            .then_with(|| b.year_month.cmp(&a.year_month))
            .then_with(|| {
                sunrise_launcher::backend::compare_game_versions(&b.build.tag, &a.build.tag)
            })
            .then_with(|| a.order.cmp(&b.order))
    });
    let mut out = Vec::new();
    let mut heading = String::new();
    for row in rows {
        let under = group_heading(row.line.as_ref(), row.channel, &row.year_month);
        if under != heading {
            out.push(Line::Head(under.clone()));
            heading = under;
        }
        out.push(Line::Build(row.build));
    }
    out
}

#[derive(Clone, Copy)]
pub(super) struct ListFilter<'a> {
    pub(super) query: &'a str,
    pub(super) line: Option<&'a instances::GameLine>,
    pub(super) show_dev: bool,
}

/// The list for `filter.query`: the installed builds (`current` first), then downloadable builds of
/// `releases` grouped by game line (newest first), channel, and month.
pub(super) fn lines(
    releases: &[Release],
    installed: &[String],
    installed_lines: &std::collections::BTreeMap<String, instances::GameLine>,
    current: Option<&str>,
    channel: Channel,
    filter: ListFilter<'_>,
) -> Vec<Line> {
    let words: Vec<String> = filter
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let day_of = |tag: &str| {
        sunrise_launcher::nightly::date_of(tag)
            .or_else(|| backend::dev_date(tag))
            .map(str::to_owned)
            .or_else(|| {
                releases
                    .iter()
                    .find(|r| r.tag == tag)
                    .map(|r| r.date.clone())
            })
            .unwrap_or_default()
    };
    let wanted = |b: &Build, day: &str| {
        let hay = format!("{} {} {} {day}", b.tag, b.name, b.about).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    let include_dev = filter.show_dev || channel == Channel::Dev;
    let game = |tag: &str| {
        !native_mods::is_native(tag)
            && filter.line.is_none_or(|line| {
                backend::installed_tag_line(tag, installed_lines).as_ref() == Some(line)
            })
            && (include_dev || Some(tag) == current || backend::dev_date(tag).is_none())
    };
    let mut out = Vec::new();
    let mut have: Vec<&String> = installed.iter().filter(|t| game(t)).collect();
    have.sort_by(|a, b| {
        (Some(b.as_str()) == current)
            .cmp(&(Some(a.as_str()) == current))
            .then_with(|| sunrise_launcher::backend::compare_game_versions(b, a))
    });
    let have: Vec<Line> = have
        .into_iter()
        .map(|tag| (build(tag, &day_of(tag), true), day_of(tag)))
        .filter(|(b, day)| wanted(b, day))
        .map(|(b, _)| Line::Build(b))
        .collect();
    if !have.is_empty() {
        out.push(Line::Head(tr("Installed").to_string()));
        out.extend(have);
    }
    out.extend(downloadable_lines(
        releases,
        installed,
        filter.line,
        include_dev,
        day_of,
        wanted,
    ));
    out
}
