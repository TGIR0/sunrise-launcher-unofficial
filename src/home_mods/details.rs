//! What a card on the Mods, Packs or Shaders tab opens. A registry mod, and a local or from-source mod,
//! open their own page (`mods`): the page a mod has in Discover, or the installed row's page.
//! A pack has no page of its own in the registry, so its card opens this sheet: what it is,
//! where it lies, and what can be done to it.
use super::*;
use crate::widgets::button::{danger, primary, secondary};

impl Launcher {
    /// Opens what a press on a card opens.
    pub(super) fn open_home_item(&mut self, open: Open) {
        match open {
            Open::Project(id) => self.mods_show_project(id),
            Open::Installed(id) => {
                if !self.open_mod_named(&id) {
                    crate::toast::say(tr(
                        "This mod's page isn't ready yet. Try again in a moment.",
                    ));
                }
            }
            Open::Pack(kind, file) => self.open_pack_details(Collection::of_packs(kind), &file),
        }
    }

    /// Opens the sheet of the pack of `collection` that is this file.
    pub(crate) fn open_pack_details(&mut self, collection: Collection, file: &str) {
        let Some(item) = self.home_item(collection, file) else {
            return;
        };
        self.ui.home.tabs.pack_details = Some(item);
        self.open_sheet(crate::sheets::Sheet::PackDetails);
    }

    /// The search's pack: Home's Packs or Shaders tab, with the pack's sheet open when it is
    /// listed.
    pub(crate) fn open_pack_named(&mut self, kind: PackKind, title: String) {
        let collection = Collection::of_packs(kind);
        self.show_home_tab(collection);
        let file = self.ui.home.mods.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .tabs
                .items(collection)
                .iter()
                .find(|item| item.name == title || item.id == title)
                .map(|item| item.id.clone())
        });
        if let Some(file) = file {
            self.open_pack_details(collection, &file);
        }
    }

    /// The pack's sheet: its picture and name, whether it is on, its file and where it lies,
    /// with Show in folder, the switch and Remove. None when the pack is gone (a change
    /// elsewhere removed it).
    pub(crate) fn pack_details_sheet(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let shown = self.ui.home.tabs.pack_details.clone()?;
        let collection = match shown.kind {
            Kind::Shader => Collection::Shader,
            _ => Collection::Resource,
        };
        let item = self.home_item(collection, &shown.id)?;
        let home = self.home_item_home()?;
        let kind = collection.pack_kind()?;
        let path = home.join(kind.folder()).join(&item.id);
        let p = crate::paint::palette();
        let row = |key: &'static str, value: String, mono: bool| {
            div()
                .flex()
                .gap(px(12.))
                .py(px(4.))
                .text_size(px(crate::tokens::LABEL))
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .text_color(gpui::rgb(p.muted))
                        .child(key),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(mono, |d| d.font_family(crate::theme::MONO))
                        .child(crate::selectable::selectable(value)),
                )
        };
        let picture = self.home_item_picture(&item, cx);
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(picture)
            .child(
                div()
                    .min_w_0()
                    .child(crate::sheets::title(item.name.clone())),
            );
        let state = if item.on { tr("On") } else { tr("Off") };
        let actions = self.pack_actions(collection, &item, path.clone(), cx);
        let body = div()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(row(
                        tr("Type"),
                        match kind {
                            PackKind::Resource => tr("Resource pack"),
                            PackKind::Shader => tr("Shader pack"),
                        }
                        .to_owned(),
                        false,
                    ))
                    .child(row(tr("State"), state.to_owned(), false))
                    .child(row(tr("File"), item.id.clone(), true))
                    .child(row(tr("Location"), path.display().to_string(), true)),
            )
            .child(actions);
        Some(crate::sheets::frame("home-pack-details", 560., body, cx))
    }

    /// The row of buttons under a pack's sheet: Show in folder, the switch, Remove and Close.
    fn pack_actions(
        &mut self,
        collection: Collection,
        item: &Item,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = item.id.clone();
        let toggle_key = key.clone();
        let remove_key = key.clone();
        let reveal = path;
        let locked = self.mods_locked();
        let dim = |button: Stateful<Div>| match locked {
            Some(why) => {
                crate::widgets::disabled(button).tooltip(crate::widgets::tooltip::tip(why))
            }
            None => button,
        };
        let toggle = dim(secondary(
            "home-pack-toggle",
            if item.on { tr("Disable") } else { tr("Enable") },
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.home_item_toggle(collection, &toggle_key, cx);
            this.close_sheet();
            cx.notify();
        })));
        let remove = dim(
            danger("home-pack-remove", tr("Remove…")).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.close_sheet();
                    this.home_pack_remove(collection, &remove_key);
                    cx.notify();
                },
            )),
        );
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                secondary("home-pack-folder", tr("Show in folder")).on_click(move |_, _, cx| {
                    cx.reveal_path(&reveal);
                }),
            )
            .child(toggle)
            .child(remove)
            .child(div().flex_1())
            .child(
                primary("home-pack-close", tr("Close")).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.close_sheet();
                        cx.notify();
                    },
                )),
            );
        actions
    }

    /// "Remove {name}?" for one pack, from its menu or its sheet: what happens, Cancel and
    /// Remove. None when nothing is pending, or the pack is gone.
    pub(crate) fn pack_remove_sheet(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (collection, shown) = self.ui.home.mods.remove_pack.clone()?;
        let item = self.home_item(collection, &shown.id)?;
        let kind = collection.pack_kind()?;
        let locked = self.mods_locked();
        let key = item.id.clone();
        let remove = danger("home-pack-remove-confirm", tr("Remove"));
        let remove = match locked {
            Some(why) => {
                crate::widgets::disabled(remove).tooltip(crate::widgets::tooltip::tip(why))
            }
            None => remove.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.home_pack_removed(kind, &key, cx);
                cx.notify();
            })),
        };
        let body = div()
            .flex()
            .flex_col()
            .child(crate::sheets::title(trf(
                "Remove {name}?",
                &[("name", &item.name)],
            )))
            .child(
                div()
                    .text_color(gpui::rgb(crate::paint::palette().muted))
                    .child(tr(
                        "This pack will move to the Trash. You can restore it from there.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(secondary("home-pack-remove-cancel", tr("Cancel")).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.close_sheet();
                            cx.notify();
                        }),
                    ))
                    .child(remove),
            );
        Some(crate::sheets::frame("home-pack-remove", 450., body, cx))
    }

    /// The question's Remove: closes it and removes the pack, leaving the ticks alone.
    fn home_pack_removed(&mut self, kind: PackKind, key: &str, cx: &mut Context<Self>) {
        self.ui.home.mods.remove_pack = None;
        self.close_sheet();
        if let Some(home) = self.home_item_home() {
            self.run_pack_change(
                home,
                kind,
                vec![key.to_owned()],
                crate::mods::selection::PackOp::Remove,
                true,
                cx,
            );
        }
    }
}
