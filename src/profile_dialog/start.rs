//! The new-profile dialog's first steps: how to start (fresh, or from another launcher), then
//! which launcher, then which of its profiles. The form (`profile_dialog.rs`) comes after.
//! Each launcher is read only once it is chosen, with placeholder rows while it is.
use super::*;
use crate::widgets::button::secondary;
use crate::widgets::focus::Reach;
use gpui::AnimationExt as _;
use instances::{Foreign, ImportLauncher};
use std::time::{Duration, Instant};

/// The least time the placeholders show, so a launcher read at once doesn't flash them.
const LEAST_LOOK: Duration = Duration::from_millis(450);
/// The lists' height: the same for the placeholders, the profiles and a note, so a step keeps
/// its size while its list comes in.
const LIST_HEIGHT: f32 = 292.;
/// The launchers' grid shows two rows of three: with more launchers than fit beside Another
/// folder, the first `FIRST_LAUNCHERS` and a More card that shows the rest.
const FIRST_LAUNCHERS: usize = 4;
/// More profiles than this get a search over them.
const SEARCH_FROM: usize = 6;

/// Which of the first steps the dialog is on, if any.
pub(super) enum Step {
    Choose,
    Launcher,
    Profiles(usize),
}

impl Launcher {
    /// The step the dialog is on before its form, if it is.
    pub(super) fn start_step(&self) -> Option<Step> {
        let d = self.instances.dialog.as_ref()?;
        if d.choosing {
            return Some(Step::Choose);
        }
        let state = d.import.as_ref().filter(|s| s.picked.is_none())?;
        Some(match state.launcher {
            Some(n) => Step::Profiles(n),
            None => Step::Launcher,
        })
    }

    /// The step's sheet: a heading, its part, and Back and Cancel.
    pub(super) fn start_sheet(&mut self, step: Step, cx: &mut Context<Self>) -> Stateful<Div> {
        let (key, title, line, body): (SharedString, String, String, AnyElement) = match step {
            Step::Choose => (
                "choose".into(),
                tr("New profile").into(),
                tr("How do you want to start?").into(),
                self.start_cards(cx).into_any_element(),
            ),
            Step::Launcher => (
                "launcher".into(),
                tr("Import from another launcher").into(),
                tr("Choose the launcher your profile is in.").into(),
                self.import_launchers(cx),
            ),
            Step::Profiles(n) => self.profiles_part(n, cx),
        };
        let back = !matches!(step, Step::Choose);
        let p = palette();
        let head = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(24.))
            .pb(px(16.))
            .child(
                div()
                    .text_size(px(tokens::HEADING))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(tokens::LABEL))
                    .text_color(rgb(p.muted))
                    .child(line),
            );
        // A new step fades in where the last one was.
        let part = div().px(px(24.)).child(body).with_animation(
            ElementId::Name(format!("new-step-{key}").into()),
            crate::motion::eased(sunrise_launcher_theme::QUICK),
            |d, t| d.opacity(t),
        );
        let plate = div()
            .flex()
            .flex_col()
            .w_full()
            .child(head)
            .child(part)
            .child(self.start_foot(back, cx));
        crate::sheets::modal_plate(
            "new-profile",
            720.,
            plate,
            cx,
            Launcher::close_instance_dialog,
            0.,
            p.background,
        )
    }

    /// Back (after the first step), then Cancel.
    fn start_foot(&self, back: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mt(px(20.))
            .px(px(24.))
            .py(px(14.))
            .border_t_1()
            .border_color(rgb(palette().divider))
            .when(back, |d| d.child(back_button(cx)))
            .child(div().flex_1())
            .child(
                secondary("new-cancel", tr("Cancel")).on_click(cx.listener(|this, _, _, cx| {
                    this.close_instance_dialog();
                    cx.notify();
                })),
            )
    }

    /// Start fresh and Import from another launcher, side by side.
    fn start_cards(&mut self, cx: &mut Context<Self>) -> Div {
        let fresh = start_card(
            "new-start-fresh",
            "plus-sign",
            tr("Start fresh"),
            tr("Empty, or a copy of a profile you have"),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.instances.dialog.as_mut() {
                d.choosing = false;
            }
            this.focus_handle(Field::InstanceName, cx);
            this.servers.focus_soon = Some(Field::InstanceName);
            cx.notify();
        }));
        let import = start_card(
            "new-start-import",
            "download-04",
            tr("Import from another launcher"),
            tr("Worlds, options and packs"),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.instances.dialog.as_mut() {
                d.choosing = false;
            }
            this.import_start(cx);
            cx.notify();
        }));
        div().flex().gap(px(12.)).child(fresh).child(import)
    }

    /// The launchers on this computer, then a folder chosen by hand.
    fn import_launchers(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let state = self
            .instances
            .dialog
            .as_ref()
            .and_then(|d| d.import.as_ref());
        let launchers = state.map(|s| s.launchers.clone()).unwrap_or_default();
        let more = state.is_some_and(|s| s.more);
        let folded = !more && launchers.len() > FIRST_LAUNCHERS + 1;
        let shown = if folded {
            FIRST_LAUNCHERS
        } else {
            launchers.len()
        };
        let mut grid = div().grid().grid_cols(3).gap(px(10.));
        for (n, launcher) in launchers.iter().enumerate().take(shown) {
            grid = grid.child(launcher_card(n, launcher).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.import_open_launcher(n, cx);
                    cx.notify();
                },
            )));
        }
        if folded {
            grid = grid.child(self.import_more_card(launchers.len() - shown, cx));
        }
        let grid = grid.child(self.import_folder_card(cx));
        div()
            .id("new-import-launchers")
            .h(px(LIST_HEIGHT))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(launchers.is_empty(), |d| {
                d.child(note(tr("No other launchers found on this computer.")))
            })
            .child(grid)
            .into_any_element()
    }

    /// The profiles step: the launcher's name, and its profiles or the placeholders while they
    /// are read.
    fn profiles_part(
        &mut self,
        n: usize,
        cx: &mut Context<Self>,
    ) -> (SharedString, String, String, AnyElement) {
        let state = self
            .instances
            .dialog
            .as_ref()
            .and_then(|d| d.import.as_ref());
        let name = state
            .and_then(|s| s.launchers.get(n))
            .map(|l| l.name().to_owned())
            .unwrap_or_default();
        let found = state.and_then(|s| s.found.clone());
        let line = match &found {
            None => tr("Looking for profiles…").to_owned(),
            Some(all) if all.is_empty() => tr("Nothing to import here.").to_owned(),
            Some(_) => tr("Choose a profile to import.").to_owned(),
        };
        let body = match found {
            None => div()
                .h(px(LIST_HEIGHT))
                .child(crate::widgets::feedback::skeleton_rows(5))
                .into_any_element(),
            Some(all) => self.import_profiles(n, &name, all, cx),
        };
        (format!("profiles-{n}").into(), name, line, body)
    }

    /// The profiles read, searchable when there are many, or a note and the folder row.
    fn import_profiles(
        &mut self,
        n: usize,
        name: &str,
        all: Vec<Foreign>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let searching = all.len() > SEARCH_FROM;
        let query = self
            .servers
            .value(Field::ImportSearch)
            .trim()
            .to_lowercase();
        let search = searching.then(|| {
            self.field(Field::ImportSearch, tr("Search profiles"), 300., cx)
                .w_full()
                .mb(px(8.))
        });
        let mut list =
            scroll_list("new-import-list").when(searching, |d| d.h(px(LIST_HEIGHT - 44.)));
        if all.is_empty() {
            return self.import_nothing(name, cx);
        }
        let mut shown = 0;
        for (i, f) in all.iter().enumerate() {
            let hay = format!("{} {}", f.name, f.version.as_deref().unwrap_or(""));
            if !query.is_empty() && !hay.to_lowercase().contains(&query) {
                continue;
            }
            shown += 1;
            list = list.child(self.import_row(i, f, cx));
        }
        if shown == 0 && !all.is_empty() {
            list = list.child(note(tr("No profile matches your search.")));
        }
        // The profiles fade in over where the placeholders were.
        div()
            .flex()
            .flex_col()
            .children(search)
            .child(list)
            .with_animation(
                ElementId::named_usize("new-import-found", n),
                crate::motion::eased(sunrise_launcher_theme::QUICK),
                |d, t| d.opacity(t),
            )
            .into_any_element()
    }

    /// "Another folder…" as the launchers' last card, drawn dashed: a game folder or one
    /// profile's folder, chosen by hand.
    fn import_folder_card(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = palette();
        card("new-import-folder", 0)
            .border_dashed()
            .bg(gpui::transparent_black())
            .child(tile(
                crate::widgets::icons::line("folder-01", 20., rgb(p.text).into()),
                p.hover,
            ))
            .child(card_name(tr("Another folder…")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.import_find_folder(cx);
                cx.notify();
            }))
    }

    /// More: the launchers past the first few, `hidden` of them.
    fn import_more_card(&self, hidden: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = palette();
        card("new-import-more", 0)
            .child(tile(
                crate::widgets::icons::line("more-horizontal", 20., rgb(p.text).into()),
                p.hover,
            ))
            .child(card_name(&trf(
                "{count} more",
                &[("count", &hidden.to_string())],
            )))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(state) = this
                    .instances
                    .dialog
                    .as_mut()
                    .and_then(|d| d.import.as_mut())
                {
                    state.more = true;
                }
                cx.notify();
            }))
    }

    /// A launcher whose folders hold nothing to bring: why, and a folder to choose instead.
    fn import_nothing(&self, launcher: &str, cx: &mut Context<Self>) -> AnyElement {
        let choose = secondary("new-import-choose", tr("Choose a folder…")).on_click(cx.listener(
            |this, _, _, cx| {
                this.import_find_folder(cx);
                cx.notify();
            },
        ));
        div()
            .h(px(LIST_HEIGHT))
            .flex()
            .child(crate::widgets::feedback::empty_state_icon(
                Some("folder-01"),
                trf("No profiles in {launcher}", &[("launcher", launcher)]),
                tr("None of its profiles has worlds, options or packs. If yours is somewhere else, choose its folder."),
                Some(choose.into_any_element()),
            ))
            .into_any_element()
    }

    /// Opens the launcher at `n` of the list and reads its profiles in the background. The
    /// placeholders stay at least `LEAST_LOOK`; a read that ends after the player went back or
    /// chose another launcher is dropped.
    fn import_open_launcher(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(state) = self
            .instances
            .dialog
            .as_mut()
            .filter(|d| !d.busy)
            .and_then(|d| d.import.as_mut())
        else {
            return;
        };
        let Some(launcher) = state.launchers.get(n).cloned() else {
            return;
        };
        state.launcher = Some(n);
        state.found = None;
        state.picked = None;
        state.scan += 1;
        let scan = state.scan;
        self.servers.text(Field::ImportSearch).set(String::new());
        let started = Instant::now();
        let read = cx
            .background_executor()
            .spawn(async move { instances::import_from(&launcher) });
        cx.spawn(async move |this, cx| {
            let found = read.await;
            if let Some(rest) = LEAST_LOOK.checked_sub(started.elapsed()) {
                cx.background_executor().timer(rest).await;
            }
            let _ = this.update(cx, |this, cx| {
                let state = this
                    .instances
                    .dialog
                    .as_mut()
                    .and_then(|d| d.import.as_mut());
                if let Some(state) = state.filter(|s| s.scan == scan) {
                    state.found = Some(found);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Back one step: from a pick to its list, from a list to the launchers, and from there or
    /// the form to the first step.
    pub(super) fn profile_back(&mut self) {
        let Some(d) = self.instances.dialog.as_mut().filter(|d| !d.busy) else {
            return;
        };
        d.error = None;
        d.menu = None;
        match d.import.as_mut() {
            Some(s) if s.picked.is_some() => {
                s.picked = None;
                if s.launcher.is_none() {
                    s.found = None;
                }
            }
            Some(s) if s.launcher.is_some() => {
                s.launcher = None;
                s.found = None;
                s.scan += 1;
            }
            Some(_) => {
                d.import = None;
                d.choosing = true;
            }
            None => {
                d.copy = None;
                d.choosing = true;
            }
        }
    }

    /// Asks for a folder and reads it like a launcher's own profile; it is picked.
    fn import_find_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Choose a game folder").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { instances::read_import_folder(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(from) => this.import_add(from),
                    Err(error) => {
                        if let Some(d) = this.instances.dialog.as_mut() {
                            d.error = Some(error.into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds a profile read from a folder to the list shown (once) and picks it.
    fn import_add(&mut self, from: Foreign) {
        let Some(state) = self
            .instances
            .dialog
            .as_mut()
            .and_then(|d| d.import.as_mut())
        else {
            return;
        };
        let found = state.found.get_or_insert_with(Vec::new);
        let index = match found.iter().position(|f| f.folder == from.folder) {
            Some(index) => index,
            None => {
                found.push(from);
                found.len() - 1
            }
        };
        self.import_pick(index);
    }

    /// One profile of a launcher: its name, and what it has.
    fn import_row(&self, n: usize, f: &Foreign, cx: &mut Context<Self>) -> Stateful<Div> {
        let initial: String = f.name.chars().take(1).collect();
        list_row("new-import-row", n)
            .child(row_tile(div().child(initial.to_uppercase())))
            .child(two_lines(
                f.name.clone().into(),
                super::another_launcher::details(f).into(),
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.import_pick(n);
                cx.notify();
            }))
    }
}

/// One of the first step's two cards: an icon, a name and a line.
fn start_card(id: &'static str, icon: &'static str, title: &str, line: &str) -> Stateful<Div> {
    let p = palette();
    div()
        .id(id)
        .reach()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(20.))
        .rounded(tokens::r(tokens::R_PANEL))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.raised))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(p.hover)))
        .child(
            div()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(tokens::r(tokens::R_SMALL))
                .bg(rgb(p.hover))
                .child(crate::widgets::icons::line(icon, 20., rgb(p.text).into())),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(tokens::LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(tokens::SMALL))
                        .text_color(rgb(p.muted))
                        .child(line.to_owned()),
                ),
        )
}

/// A launcher's card: its logo (or its initial on a plain tile), and its name.
fn launcher_card(n: usize, launcher: &ImportLauncher) -> Stateful<Div> {
    let p = palette();
    let mark = match logo_file(launcher.name()) {
        Some(file) => div().size(px(40.)).flex_none().child(
            gpui::img(format!("launchers/{file}"))
                .size_full()
                .object_fit(gpui::ObjectFit::Contain),
        ),
        None => {
            let initial: String = launcher.name().chars().take(1).collect();
            tile(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child(initial),
                p.hover,
            )
        }
    };
    card("new-import-launcher", n)
        .child(mark)
        .child(card_name(launcher.name()))
}

/// The file of a launcher's logo under `assets/media/launchers/` (its sources are listed there).
fn logo_file(name: &str) -> Option<&'static str> {
    Some(match name {
        "Horizon" => "horizon.png",
        "Prism Launcher" => "prism.png",
        "MultiMC" => "multimc.png",
        "Modrinth App" => "modrinth.png",
        "ATLauncher" => "atlauncher.png",
        "GDLauncher" => "gdlauncher.png",
        "CurseForge" => "curseforge.png",
        "Minecraft Launcher" => "minecraft.png",
        _ => return None,
    })
}

/// The bytes of a launcher's logo, served to `img` as `launchers/<file>`.
pub(crate) fn launcher_logo_asset(path: &str) -> Option<&'static [u8]> {
    Some(match path.strip_prefix("launchers/")? {
        "horizon.png" => include_bytes!("../../assets/media/launchers/horizon.png"),
        "prism.png" => include_bytes!("../../assets/media/launchers/prism.png"),
        "multimc.png" => include_bytes!("../../assets/media/launchers/multimc.png"),
        "modrinth.png" => include_bytes!("../../assets/media/launchers/modrinth.png"),
        "atlauncher.png" => include_bytes!("../../assets/media/launchers/atlauncher.png"),
        "gdlauncher.png" => include_bytes!("../../assets/media/launchers/gdlauncher.png"),
        "curseforge.png" => include_bytes!("../../assets/media/launchers/curseforge.png"),
        "minecraft.png" => include_bytes!("../../assets/media/launchers/minecraft.png"),
        _ => return None,
    })
}

/// A card of the launchers' grid: a tile over a name, lit under the pointer.
fn card(id: &'static str, n: usize) -> Stateful<Div> {
    let p = palette();
    div()
        .id(ElementId::named_usize(id, n))
        .reach()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .h(px(104.))
        .p(px(14.))
        .rounded(tokens::r(tokens::R_PANEL))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.raised))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(p.hover)))
}

/// A card's name, cut short when it doesn't fit.
fn card_name(name: &str) -> Div {
    div()
        .max_w_full()
        .truncate()
        .text_size(px(tokens::LABEL))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name.to_owned())
}

/// A list that scrolls once it is taller than the step.
fn scroll_list(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(1.))
        .h(px(LIST_HEIGHT))
        .overflow_y_scroll()
}

/// A row of a step's list, 44 px, lit under the pointer.
fn list_row(id: &'static str, n: usize) -> Stateful<Div> {
    let p = palette();
    div()
        .id(ElementId::named_usize(id, n))
        .reach()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(44.))
        .px(px(8.))
        .rounded(tokens::r(tokens::R_SMALL))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(p.hover)))
}

/// The square at a card's top, in `fill`.
fn tile(inside: impl IntoElement, fill: u32) -> Div {
    div()
        .flex_none()
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::r(tokens::R_CONTROL))
        .bg(rgb(fill))
        .child(inside)
}

/// The small square at a row's start.
fn row_tile(inside: impl IntoElement) -> Div {
    div()
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(tokens::r(tokens::R_SMALL))
        .bg(rgb(palette().hover))
        .text_size(px(tokens::LABEL))
        .font_weight(FontWeight::SEMIBOLD)
        .child(inside)
}

/// A row's name over its muted line.
fn two_lines(name: SharedString, line: SharedString) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().text_size(px(tokens::LABEL)).child(name))
        .child(
            div()
                .truncate()
                .text_size(px(tokens::SMALL))
                .text_color(rgb(palette().muted))
                .child(line),
        )
}

/// A muted line in a list's place.
fn note(text: impl Into<SharedString>) -> Div {
    div()
        .py(px(10.))
        .px(px(8.))
        .text_size(px(tokens::LABEL))
        .text_color(rgb(palette().muted))
        .child(text.into())
}

/// Back: one step back.
pub(super) fn back_button(cx: &mut Context<Launcher>) -> Stateful<Div> {
    let look = crate::widgets::button::Look::new(
        crate::widgets::button::Style::Secondary,
        crate::widgets::button::Size::Medium,
    )
    .icon("arrow-left-01");
    crate::widgets::button::button("new-back", tr("Back"), look).on_click(cx.listener(
        |this, _, _, cx| {
            this.profile_back();
            cx.notify();
        },
    ))
}
