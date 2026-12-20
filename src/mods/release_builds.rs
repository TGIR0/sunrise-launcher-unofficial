//! The builds one registry release works on, opened from its row on the mod's page: what the
//! index says of each build, and where it says nothing, what this computer found.
use super::model::discover_v2::{self, BuildFit};
use super::ui::*;
use super::*;
use crate::paint::palette;
use crate::sheets::{build_name_with_commit, Sheet};
use std::collections::BTreeMap;
use sunrise_launcher::native_mods::local_fit;

type GroupedReleaseBuilds<'a> = Vec<(Option<instances::GameLine>, Vec<&'a (String, BuildFit)>)>;

fn group_release_builds<'a>(
    builds: &'a [(String, BuildFit)],
    wanted: &[BuildFit],
) -> GroupedReleaseBuilds<'a> {
    let mut named: BTreeMap<instances::GameLine, Vec<&'a (String, BuildFit)>> = BTreeMap::new();
    let mut other: Vec<&'a (String, BuildFit)> = Vec::new();
    for entry in builds {
        if !wanted.contains(&entry.1) {
            continue;
        }
        match instances::GameLine::of_tag(&entry.0) {
            Some(line) => named.entry(line).or_default().push(entry),
            None => other.push(entry),
        }
    }
    let mut groups: GroupedReleaseBuilds<'a> = named
        .into_iter()
        .rev()
        .map(|(line, rows)| (Some(line), rows))
        .collect();
    if !other.is_empty() {
        groups.push((None, other));
    }
    groups
}

fn line_heading(line: Option<&instances::GameLine>) -> String {
    match line {
        Some(line) => trf("Minecraft {version}", &[("version", line.as_str())]),
        None => tr("Other").to_owned(),
    }
}

fn release_builds_section(
    heading: &'static str,
    builds: &[(String, BuildFit)],
    wanted: &[BuildFit],
    profile_build: Option<&str>,
) -> Option<Div> {
    let groups = group_release_builds(builds, wanted);
    if groups.is_empty() {
        return None;
    }
    let p = palette();
    let content = groups.into_iter().map(|(line, entries)| {
        let rows = entries.into_iter().map(|(build, fit)| {
            let here = matches!(fit, BuildFit::FitsHere | BuildFit::DoesNotFitHere);
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .py(px(3.))
                .child(
                    div()
                        .text_size(px(tokens::LABEL))
                        .child(build_name_with_commit(build)),
                )
                .children(
                    (profile_build == Some(build.as_str()))
                        .then(|| muted(tr("This profile's build"))),
                )
                .children(here.then(|| muted(tr("Checked on this computer"))))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(c(p.muted))
                    .child(line_heading(line.as_ref())),
            )
            .children(rows)
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.muted))
                    .child(heading),
            )
            .children(content),
    )
}

impl Launcher {
    /// Opens the builds window for release `version` of registry project `id`.
    pub(super) fn open_release_builds(&mut self, id: &str, version: &str) {
        let Some(catalog) = sunrise::v2::known_index() else {
            return;
        };
        self.mods_state.release_builds =
            discover_v2::release_builds(&catalog.index, id, version, &local_fit::kept);
        if self.mods_state.release_builds.is_some() {
            self.open_sheet(Sheet::ReleaseBuilds);
        }
    }

    pub(crate) fn release_builds_sheet(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let shown = self.mods_state.release_builds.as_ref()?;
        let profile_build = self.selected_exact_build();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(crate::sheets::title(trf(
                "{mod} {version}",
                &[("mod", &shown.name), ("version", &shown.version)],
            )))
            .child(muted(trf(
                "Made for {build}",
                &[("build", &build_name_with_commit(&shown.made_for))],
            )))
            .child(
                div()
                    .id("release-builds-list")
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(release_builds_section(
                        tr("Works on"),
                        &shown.builds,
                        &[BuildFit::Fits, BuildFit::FitsHere],
                        profile_build.as_deref(),
                    ))
                    .children(release_builds_section(
                        tr("Doesn't work on"),
                        &shown.builds,
                        &[BuildFit::DoesNotFit, BuildFit::DoesNotFitHere],
                        profile_build.as_deref(),
                    ))
                    .children(release_builds_section(
                        tr("Not checked yet"),
                        &shown.builds,
                        &[BuildFit::NotChecked],
                        profile_build.as_deref(),
                    )),
            )
            .child(div().flex().justify_end().child(
                crate::frame::primary("release-builds-close", tr("Close")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_sheet();
                        cx.notify();
                    },
                )),
            ));
        Some(crate::sheets::frame("release-builds", 520., body, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_builds_group_newest_minecraft_line_first_then_other() {
        let builds = vec![
            ("v1.0.0".into(), BuildFit::Fits),
            ("26.3-0.1.0".into(), BuildFit::Fits),
            ("nightly-26.4-2026-12-20-1a2b3c4".into(), BuildFit::Fits),
            ("dev-26.4.1-2026-12-20-2b3c4d5".into(), BuildFit::FitsHere),
            ("nightly-2026-11-17-aaaaaaa".into(), BuildFit::Fits),
            ("26.4-0.1.0".into(), BuildFit::DoesNotFit),
        ];
        let grouped = group_release_builds(&builds, &[BuildFit::Fits, BuildFit::FitsHere]);
        let summary: Vec<(Option<&str>, Vec<&str>)> = grouped
            .iter()
            .map(|(line, rows)| {
                (
                    line.as_ref().map(instances::GameLine::as_str),
                    rows.iter().map(|(tag, _)| tag.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some("26.4.1"), vec!["dev-26.4.1-2026-12-20-2b3c4d5"]),
                (Some("26.4"), vec!["nightly-26.4-2026-12-20-1a2b3c4"]),
                (
                    Some("26.3"),
                    vec!["26.3-0.1.0", "nightly-2026-11-17-aaaaaaa"],
                ),
                (None, vec!["v1.0.0"]),
            ]
        );
    }
}
