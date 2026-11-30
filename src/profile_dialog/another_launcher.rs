//! Starting from another launcher (the dialog's first step, `start.rs`): the profiles other launchers keep, found on this
//! computer (or in a folder the player points at), and what of one to bring into the new
//! profile. Creating it runs in the background, with its progress and Stop in the status strip;
//! a stop leaves no profile behind.
use super::copy_box::{is_on, slot};
use super::*;
use crate::widgets::button::{link, secondary};
use crate::widgets::check::{checkbox, Tick};
use crate::widgets::focus::Reach;
use gpui::AnimationExt as _;
use instances::{CopyOptions, Foreign, ImportProgress};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use sunrise_launcher::native_mods::Cancellation;

/// The options an import can offer, in `copy_box::slot` order: play time, worlds, options, resource
/// packs, screenshots, shader packs, servers. Mods are never among them.
const LABELS: [&str; 7] = [
    i18n::tr_key("Keep play time"),
    i18n::tr_key("Worlds"),
    i18n::tr_key("Options and keys"),
    i18n::tr_key("Resource packs"),
    i18n::tr_key("Screenshots"),
    i18n::tr_key("Shader packs"),
    i18n::tr_key("Servers"),
];

/// The dialog's state while it starts from another launcher.
#[derive(Default)]
pub(crate) struct ImportState {
    /// What was found: None while it is still being looked for.
    pub(crate) found: Option<Vec<Foreign>>,
    /// The profile chosen, as an index into `found`.
    pub(crate) picked: Option<usize>,
    /// What of it to bring.
    pub(crate) options: CopyOptions,
    /// The launchers on this computer (`start.rs`), and the one whose profiles are shown.
    pub(super) launchers: Vec<instances::ImportLauncher>,
    pub(super) launcher: Option<usize>,
    /// More was pressed: every launcher found is shown, not only the first few.
    pub(super) more: bool,
    /// Counts the launchers opened, so a read that ends after another was opened is dropped.
    pub(super) scan: u64,
    /// The name the pick put in the name field: a name the player typed over it is kept.
    prefilled: Option<String>,
}

impl ImportState {
    /// The name the pick put in the name field, if it did.
    pub(crate) fn prefilled(&self) -> Option<&str> {
        self.prefilled.as_deref()
    }

    /// A start from another launcher: the launchers on this computer, none chosen yet.
    pub(super) fn looking() -> Self {
        Self {
            launchers: instances::import_launchers(
                sunrise_launcher::carry_over::horizon_roots().map(|roots| {
                    instances::HorizonFolders {
                        game: roots.game,
                        launcher: roots.launcher,
                    }
                }),
            ),
            ..Self::default()
        }
    }

    /// The profile chosen.
    pub(crate) fn chosen(&self) -> Option<&Foreign> {
        self.found.as_ref()?.get(self.picked?)
    }
}

/// The import that is running, as the status strip shows it.
pub(crate) struct Importing {
    pub(crate) name: String,
    pub(crate) cancel: Cancellation,
    pub(crate) progress: Arc<ImportProgress>,
}

/// A profile's muted line: its game version, its worlds and when it was last played.
pub(super) fn details(f: &Foreign) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(f.version.clone());
    parts.push(match f.contents.worlds {
        1 => tr("1 world").to_owned(),
        n => trf("{count} worlds", &[("count", &n.to_string())]),
    });
    if let Some(secs) = f.last_played {
        let when = UNIX_EPOCH + Duration::from_secs(secs);
        parts.push(trf(
            "Played {when}",
            &[("when", &crate::worlds_page::ago(when))],
        ));
    }
    parts.join(" · ")
}

/// What the count beside option `n` says.
fn count_of(f: &Foreign, n: usize) -> String {
    let c = &f.contents;
    match n {
        0 => f
            .played_secs
            .map(|s| instances::play_time(Duration::from_secs(s)))
            .unwrap_or_default(),
        1 => c.worlds.to_string(),
        3 => c.resource_packs.to_string(),
        4 => c.screenshots.to_string(),
        5 => c.shader_packs.to_string(),
        _ => String::new(),
    }
}

impl Launcher {
    /// Start from another launcher: which launchers are here is quick to see; each one's
    /// profiles are read once it is chosen (`start.rs`).
    pub(super) fn import_start(&mut self, cx: &mut Context<Self>) {
        self.servers.text(Field::ImportSearch).set(String::new());
        let Some(d) = self.instances.dialog.as_mut().filter(|d| !d.busy) else {
            return;
        };
        d.copy = None;
        d.error = None;
        d.menu = None;
        d.import = Some(ImportState::looking());
        cx.notify();
    }

    /// Picks the profile at `index` of the list: its things are offered, all ticked, and the name
    /// field is filled with its name unless the player typed another.
    pub(super) fn import_pick(&mut self, index: usize) {
        let Some(state) = self
            .instances
            .dialog
            .as_mut()
            .and_then(|d| d.import.as_mut())
        else {
            return;
        };
        let Some(from) = state.found.as_ref().and_then(|f| f.get(index)).cloned() else {
            return;
        };
        state.picked = Some(index);
        state.options = from.offered();
        let previous = state.prefilled.clone();
        let typed = self.servers.value(Field::InstanceName).trim().to_owned();
        if typed.is_empty() || previous.as_deref() == Some(typed.as_str()) {
            self.servers
                .text(Field::InstanceName)
                .set(from.name.clone());
            if let Some(state) = self
                .instances
                .dialog
                .as_mut()
                .and_then(|d| d.import.as_mut())
            {
                state.prefilled = Some(from.name);
            }
        }
        if let Some(d) = self.instances.dialog.as_mut() {
            d.error = None;
        }
    }

    /// The dialog body once a launcher's profile is picked: what of it to import.
    pub(super) fn import_body(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.instances.dialog.as_ref()?.import.as_ref()?;
        let from = state.chosen()?.clone();
        let options = state.options;
        Some(self.import_box(&from, options, cx))
    }

    /// The ticks of what the pick has, two to a line, each with how many there are.
    fn import_grid(
        &mut self,
        from: &Foreign,
        options: CopyOptions,
        shown: &[usize],
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette();
        let mut grid = div().flex().flex_col().gap(px(2.));
        for pair in shown.chunks(2) {
            let mut line = div().flex().gap(px(12.));
            for &n in pair {
                let on = is_on(options, n);
                let count = count_of(from, n);
                line = line.child(
                    div()
                        .id(ElementId::named_usize("new-import-option", n))
                        .reach()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(30.))
                        .px(px(4.))
                        .rounded(tokens::r(tokens::R_SMALL))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover)))
                        .child(
                            checkbox(
                                ElementId::named_usize("new-import-check", n),
                                if on { Tick::On } else { Tick::Off },
                            )
                            .tab_stop(false),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(tokens::LABEL))
                                .child(tr(LABELS[n])),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(tokens::SMALL))
                                .text_color(rgb(p.muted))
                                .child(count),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(state) = this
                                .instances
                                .dialog
                                .as_mut()
                                .filter(|d| !d.busy)
                                .and_then(|d| d.import.as_mut())
                            {
                                let value = slot(&mut state.options, n);
                                *value = !*value;
                            }
                            cx.notify();
                        })),
                );
            }
            if pair.len() == 1 {
                line = line.child(div().flex_1());
            }
            grid = grid.child(line);
        }
        grid
    }

    /// The pick's name and launcher (Back, in the footer, goes to the list).
    fn import_head(&self, from: &Foreign) -> Div {
        let p = palette();
        div().flex().items_center().gap(px(8.)).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .text_size(px(tokens::LABEL))
                .child(div().truncate().child(from.name.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(tokens::SMALL))
                        .text_color(rgb(p.muted))
                        .child(from.launcher.clone()),
                ),
        )
    }

    /// "What to import": the pick, then a tick for each thing it has, with how many, and the
    /// note that mods stay behind.
    fn import_box(
        &mut self,
        from: &Foreign,
        options: CopyOptions,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let offered = from.offered();
        // Play time comes along whenever the launcher kept one: it is no choice of its own.
        let shown: Vec<usize> = (1..LABELS.len()).filter(|n| is_on(offered, *n)).collect();
        let all_on = shown.iter().all(|n| is_on(options, *n));
        let head = self.import_head(from);
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(p.muted))
                    .child(tr("What to import")),
            )
            .child(
                link(
                    "new-import-all",
                    if all_on {
                        tr("Select none")
                    } else {
                        tr("Select all")
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(state) = this
                        .instances
                        .dialog
                        .as_mut()
                        .filter(|d| !d.busy)
                        .and_then(|d| d.import.as_mut())
                    {
                        let offered = state.chosen().map(Foreign::offered);
                        let all_on = offered.is_some_and(|o| {
                            (1..LABELS.len()).all(|n| !is_on(o, n) || is_on(state.options, n))
                        });
                        // Play time is no tick, so None leaves it as offered.
                        state.options = match (all_on, offered) {
                            (false, Some(offered)) => offered,
                            (true, Some(offered)) => CopyOptions {
                                play_time: offered.play_time,
                                ..CopyOptions::nothing()
                            },
                            _ => CopyOptions::nothing(),
                        };
                    }
                    cx.notify();
                })),
            );
        let grid = self.import_grid(from, options, &shown, cx);
        let mods = match from.contents.mods {
            0 => tr("Mods aren't imported: other launchers' mods don't run in Sunrise.").to_owned(),
            n => trf(
                "Mods aren't imported: other launchers' mods don't run in Sunrise ({count} left behind).",
                &[("count", &n.to_string())],
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .border_t_1()
            .border_color(rgb(p.divider))
            .child(head)
            .child(header)
            .child(grid)
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(p.muted))
                    .child(mods),
            )
            .with_animation(
                "new-import-box",
                crate::motion::eased(sunrise_launcher_theme::QUICK),
                |d, t| d.opacity(t),
            )
            .into_any_element()
    }

    /// While the copy runs: its name, a bar that moves with it, and Stop. The dialog keeps its
    /// choices around it, so a failure can be retried.
    pub(super) fn import_progress(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let job = self.instances.importing.as_ref()?;
        self.instances.dialog.as_ref().filter(|d| d.busy)?;
        let stopping = job.cancel.is_stopped();
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(trf("Importing {name}", &[("name", &job.name)])),
            )
            .child(
                secondary(
                    "new-import-stop",
                    if stopping {
                        tr("Stopping…")
                    } else {
                        tr("Stop")
                    },
                )
                .when(stopping, |d| d.opacity(0.45))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(job) = &this.instances.importing {
                        job.cancel.stop();
                    }
                    cx.notify();
                })),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .text_size(px(tokens::LABEL))
                .child(head)
                .child(crate::widgets::feedback::progress_bar(
                    job.progress.fraction(),
                )),
        )
    }

    /// Create with a launcher as the start: Create profile copies the pick in the background.
    /// Whether the dialog was one (so the ordinary save is not to run).
    pub(crate) fn save_import(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = self
            .instances
            .dialog
            .as_ref()
            .filter(|d| !d.busy && d.editing.is_none() && d.import.is_some())
        else {
            return false;
        };
        let name = self.servers.value(Field::InstanceName).trim().to_owned();
        let group = Some(self.servers.value(Field::InstanceGroup).trim().to_owned())
            .filter(|g| !g.is_empty());
        let state = d.import.as_ref();
        let from = state.and_then(|s| s.chosen()).cloned();
        let options = state.map_or(CopyOptions::nothing(), |s| s.options);
        let error = if self.instances.importing.is_some() {
            Some(tr("Another import is still running."))
        } else if from.is_none() {
            Some(tr("Choose a profile to import."))
        } else if name.is_empty() {
            Some(tr("A profile needs a name."))
        } else {
            None
        };
        let taken = self
            .instances
            .list
            .iter()
            .any(|i| i.name.eq_ignore_ascii_case(&name))
            .then(|| instances::name_taken(&name));
        let Some(d) = self.instances.dialog.as_mut() else {
            return true;
        };
        if let Some(error) = error.map(str::to_owned).or(taken) {
            d.error = Some(error);
            return true;
        }
        let Some(from) = from else {
            return true;
        };
        let (icon, pin, channel) = (d.icon.clone(), d.pin.clone(), d.channel);
        let picture = d
            .picture
            .as_ref()
            .map(|p| p.as_ref().map(|c| c.png.clone()));
        let cancel = Cancellation::default();
        let progress = Arc::new(ImportProgress::default());
        self.instances.importing = Some(Importing {
            name: name.clone(),
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        // The dialog stays, showing the copy, until it ends: a failure leaves the choices in it.
        if let Some(d) = self.instances.dialog.as_mut() {
            d.busy = true;
            d.error = None;
        }
        let called = name.clone();
        let task = cx.background_executor().spawn(async move {
            instances::create_importing(
                &called,
                &from,
                options,
                &cancel,
                &progress,
                picture.as_ref().map(Option::as_deref),
                |m: &mut instances::Meta| {
                    m.name = Some(name);
                    m.group = group;
                    m.icon = icon;
                    m.version = pin;
                    m.channel = Some(channel);
                },
            )
            .map_err(String::from)
        });
        self.watch_import(task, cx);
        cx.notify();
        true
    }

    /// Follows a running import: the strip's bar moves with the copy, and what it ends with is
    /// said and selected.
    fn watch_import(
        &mut self,
        task: gpui::Task<Result<instances::Instance, String>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                // The strip's bar moves with the copy.
                match this.update(cx, |this, cx| {
                    cx.notify();
                    this.instances.importing.is_some()
                }) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let stopped = this
                    .instances
                    .importing
                    .take()
                    .is_some_and(|job| job.cancel.is_stopped());
                // The dialog that started it, if it is still up, ends with it; another page the
                // player went to meanwhile is left where it is.
                let in_dialog = this
                    .instances
                    .dialog
                    .as_ref()
                    .is_some_and(|d| d.import.is_some() && d.editing.is_none());
                let on_home = this.ui.page == crate::frame::Page::Home;
                match result {
                    Ok(instance) => {
                        if in_dialog {
                            this.instances.dialog = None;
                        }
                        this.select_instance(&instance);
                        this.reload_instances();
                        this.refresh_installed();
                        let opens = matches!(
                            instance.kind,
                            instances::Kind::Default | instances::Kind::Own
                        );
                        if opens && (in_dialog || on_home) {
                            crate::toast::say(trf("Created {name}", &[("name", &instance.name)]));
                            this.navigate(crate::frame::Page::Home);
                        } else {
                            crate::toast::say(trf("Imported {name}", &[("name", &instance.name)]));
                        }
                    }
                    Err(_) if stopped => {
                        if let Some(d) = this.instances.dialog.as_mut() {
                            d.busy = false;
                        }
                        crate::toast::say(tr("The import was stopped."));
                    }
                    Err(error) => match this.instances.dialog.as_mut() {
                        Some(d) => {
                            d.busy = false;
                            d.error = Some(error);
                        }
                        None => crate::toast::fail(error),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }
}
