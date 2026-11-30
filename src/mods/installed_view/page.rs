//! What the rows of installed mods are called: the exact package's display name and the labels
//! that tell same-named mods apart. Mods › Installed is gone; the mod pages, the Remove review
//! and Home's cards read these.

use super::*;

impl Launcher {
    pub(in crate::mods) fn archive_display(&self, row: &Row) -> Option<&ArchiveDisplay> {
        self.mods_state
            .snapshot
            .as_ref()?
            .archives
            .get(row.archive_file()?)
    }

    pub(in crate::mods) fn labeled_installed_rows(&self) -> (Vec<Row>, Vec<Option<String>>) {
        let mut rows = self.rows();
        // Use the exact installed package's display name here, as in the Remove review.
        // Compute collisions before filtering so a row keeps its label when peers are hidden.
        for row in &mut rows {
            if let Some(archive) = self.archive_display(row) {
                row.title.clone_from(&archive.name);
                if row.authors.is_empty() {
                    row.authors = archive.authors.join(", ");
                }
            }
            if let Some(origin) = nightly::installed_source(row) {
                let update = self.source_update_version(origin).map(str::to_owned);
                if let Some(source) = self.source_listing(origin) {
                    row.authors = source.owner().to_owned();
                    row.collection = self.source_collection_for(source).map(Into::into);
                    row.source_listing = Some(source.clone());
                }
                row.update = update;
            }
            if let Some(origin) = row.local.as_ref().and_then(|local| local.github.as_ref()) {
                if row.authors.is_empty() && !origin.owner.is_empty() {
                    row.authors.clone_from(&origin.owner);
                }
            }
        }
        model::group_installed(&mut rows);
        use installed::{ModLabel, ModLabelSource};
        let labels = installed::colliding_mod_labels(rows.iter().map(|row| {
            let (authors, version) = self.archive_display(row).map_or_else(
                || (std::slice::from_ref(&row.authors), row.version.as_str()),
                |archive| (archive.authors.as_slice(), archive.version.as_str()),
            );
            let source = match &row.local {
                None => ModLabelSource::Registry,
                Some(local) if local.github.is_some() => ModLabelSource::Github,
                Some(_) => ModLabelSource::Local,
            };
            ModLabel {
                id: &row.id,
                name: &row.title,
                authors,
                version,
                source,
            }
        }));
        (rows, labels)
    }

    /// The libraries the profile's mods pull in, each with the mods that need it, or why they
    /// couldn't be read; None when there are none. Under the mods on Home's Mods tab.
    pub(crate) fn required_libraries_section(&self) -> Option<Div> {
        let snap = self.mods_state.snapshot.as_ref()?;
        let libs = &snap.required_libraries;
        let error = snap.builtins_error.as_deref();
        if libs.is_empty() && error.is_none() {
            return None;
        }
        let mut section = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(palette().rule())
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(14.))
                    .min_h(px(tokens::FIELD))
                    .bg(c(palette().background))
                    .child(
                        div()
                            .text_size(px(tokens::CAPTION))
                            .text_color(c(palette().muted))
                            .child(tr("REQUIRED LIBRARIES")),
                    ),
            );
        if let Some(error) = error {
            section = section.child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(palette().rule())
                    .text_size(px(tokens::SMALL))
                    .text_color(c(palette().danger))
                    .child(crate::selectable::selectable(error.to_owned())),
            );
        }
        for lib in libs {
            let required = trf(
                "Required by {mods}",
                &[("mods", &lib.required_by.join(", "))],
            );
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(palette().rule())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .child(
                                        div().text_size(px(tokens::BODY)).child(lib.name.clone()),
                                    )
                                    .child(muted(lib.version.clone())),
                            )
                            .child(muted(required)),
                    ),
            );
        }
        Some(section)
    }
}
