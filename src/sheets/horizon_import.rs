//! Opt-in Horizon data import sheet: one-time post-window offer, live progress, and cancel.
use super::*;
use sunrise_launcher::carry_over::{self, Cancel, ImportError, Outcome, Preview, Progress, Step};

use std::sync::mpsc::{Receiver, Sender};

enum Event {
    Checked {
        preview: Option<Preview>,
        prompt: bool,
    },
    Progress(Progress),
    Done(Result<Outcome, ImportError>),
}

#[derive(Default)]
pub(crate) struct State {
    /// Horizon data detected off the UI thread after the window opened.
    pub(crate) available: Option<Preview>,
    /// Active background import progress and cancel handle.
    pub(crate) running: Option<Running>,
    /// Terminal outcome shown in the sheet until dismissed.
    pub(crate) notice: Option<Notice>,
    tx: Option<Sender<Event>>,
    rx: Option<Receiver<Event>>,
}

pub(crate) struct Running {
    pub(crate) progress: Progress,
    pub(crate) cancel: Cancel,
    pub(crate) cancelling: bool,
}

pub(crate) enum Notice {
    Done(Outcome),
    Cancelled,
    Failed(String),
}

impl Launcher {
    fn horizon_import_tx(&mut self) -> Sender<Event> {
        let state = &mut self.ui.sheets.horizon_import;
        if let Some(tx) = &state.tx {
            return tx.clone();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        state.tx = Some(tx.clone());
        state.rx = Some(rx);
        tx
    }

    /// Checks for Horizon data off the UI thread after the window opens.
    pub(crate) fn check_horizon_import(&mut self) {
        let tx = self.horizon_import_tx();
        let prompt = !self.settings.horizon_import_prompted;
        std::thread::spawn(move || {
            let preview = carry_over::detect_preview();
            let _ = tx.send(Event::Checked { preview, prompt });
            crate::wake::wake();
        });
    }

    pub(crate) fn horizon_import_drain(&mut self) -> bool {
        let mut events = Vec::new();
        if let Some(rx) = &self.ui.sheets.horizon_import.rx {
            while let Ok(event) = rx.try_recv() {
                events.push(event);
            }
        }
        let changed = !events.is_empty();
        for event in events {
            match event {
                Event::Checked { preview, prompt } => {
                    let state = &mut self.ui.sheets.horizon_import;
                    state.available = preview;
                    if prompt
                        && state.available.is_some()
                        && state.running.is_none()
                        && !self.layer_open()
                    {
                        self.open_sheet(Sheet::HorizonImport);
                    }
                }
                Event::Progress(progress) => {
                    if let Some(running) = &mut self.ui.sheets.horizon_import.running {
                        running.progress = progress;
                    }
                }
                Event::Done(result) => {
                    self.ui.sheets.horizon_import.running = None;
                    let sheet_open = self.ui.sheet == Some(Sheet::HorizonImport);
                    let notice = match result {
                        Ok(outcome) => {
                            self.settings = Settings::load();
                            self.accounts = Accounts::load();
                            self.reload_instances();
                            self.refresh_installed();
                            self.load_profile_heads();
                            self.load_auth_statuses(false);
                            Notice::Done(outcome)
                        }
                        Err(ImportError::Cancelled) => Notice::Cancelled,
                        Err(error) => Notice::Failed(error.to_string()),
                    };
                    if sheet_open {
                        self.ui.sheets.horizon_import.notice = Some(notice);
                    } else {
                        self.ui.sheets.horizon_import.notice = None;
                        crate::toast::say(toast_message(&notice));
                    }
                }
            }
        }
        changed
    }

    /// Opens the Horizon import sheet from Settings › Storage.
    pub(crate) fn open_horizon_import(&mut self) {
        if self.ui.sheets.horizon_import.running.is_none() {
            self.ui.sheets.horizon_import.notice = None;
        }
        self.open_sheet(Sheet::HorizonImport);
    }

    /// Remembers "Not now" so the offer is not shown automatically again.
    pub(crate) fn dismiss_horizon_import(&mut self) {
        if !self.settings.horizon_import_prompted {
            self.settings.horizon_import_prompted = true;
            self.save_settings();
        }
        self.ui.sheets.horizon_import.notice = None;
        if self.ui.sheet == Some(Sheet::HorizonImport) {
            self.ui.sheet = None;
        }
    }

    /// Starts the accepted Horizon import off the UI thread.
    pub(crate) fn start_horizon_import(&mut self) {
        if self.ui.sheets.horizon_import.running.is_some() {
            return;
        }
        let Some(preview) = self.ui.sheets.horizon_import.available.clone() else {
            return;
        };
        if !self.settings.horizon_import_prompted {
            self.settings.horizon_import_prompted = true;
            self.save_settings();
        }
        let cancel = Cancel::default();
        self.ui.sheets.horizon_import.notice = None;
        self.ui.sheets.horizon_import.running = Some(Running {
            progress: Progress {
                step: Step::Scanning,
                files_done: 0,
                files_total: preview.file_count,
                bytes_done: 0,
                bytes_total: preview.total_bytes,
            },
            cancel: cancel.clone(),
            cancelling: false,
        });
        let tx = self.horizon_import_tx();
        let source = preview.source;
        let target = sunrise_launcher::data_location::Roots {
            launcher: backend::data_dir(),
            game: backend::game_home(),
            build: backend::build_dir(),
        };
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let result = carry_over::import_into(&source, &target, &cancel, move |progress| {
                let _ = progress_tx.send(Event::Progress(progress));
                crate::wake::wake();
            });
            let _ = tx.send(Event::Done(result));
            crate::wake::wake();
        });
    }

    /// Requests cancellation of an in-flight Horizon import (ignored once finishing).
    pub(crate) fn cancel_horizon_import(&mut self) {
        if let Some(running) = &mut self.ui.sheets.horizon_import.running {
            if running.progress.step == Step::Finishing {
                return;
            }
            running.cancelling = true;
            running.cancel.cancel();
        }
    }

    pub(super) fn horizon_import_sheet(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let body = if let Some(running) = &self.ui.sheets.horizon_import.running {
            self.horizon_import_running_body(running, cx)
        } else if let Some(notice) = &self.ui.sheets.horizon_import.notice {
            self.horizon_import_notice_body(notice, cx)
        } else if let Some(preview) = self.ui.sheets.horizon_import.available.clone() {
            self.horizon_import_offer_body(&preview, cx)
        } else {
            div()
                .flex()
                .flex_col()
                .child(title(tr("Import from Horizon").into()))
                .child(muted(tr("No Horizon data found to import.")))
                .child(div().flex().justify_end().child(
                    button("horizon-import-close", tr("Close")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.dismiss_horizon_import();
                            cx.notify();
                        },
                    )),
                ))
        };
        modal_frame("horizon-import", 540., body, cx, |this| {
            if this.ui.sheets.horizon_import.running.is_some() {
                this.ui.sheet = None;
            } else {
                this.dismiss_horizon_import();
            }
        })
    }

    fn horizon_import_offer_body(&self, preview: &Preview, cx: &mut Context<Self>) -> Div {
        let items = preview_items(preview);
        let size = storage::format_bytes(preview.total_bytes);
        div()
            .flex()
            .flex_col()
            .child(title(tr("Import from Horizon").into()))
            .child(muted(trf(
                "Horizon data was found on this computer ({size}). You can copy your {items} into Sunrise.",
                &[("size", &size), ("items", &items)],
            )))
            .child(muted(tr(
                "Horizon's own files are never changed, and you can import later in Settings → Storage.",
            )))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("horizon-import-not-now", tr("Not now")).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.dismiss_horizon_import();
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        crate::frame::primary("horizon-import-accept", tr("Import")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.start_horizon_import();
                                cx.notify();
                            }),
                        ),
                    ),
            )
    }

    fn horizon_import_running_body(&self, running: &Running, cx: &mut Context<Self>) -> Div {
        let status = if running.cancelling {
            tr("Cancelling…").to_string()
        } else {
            progress_label(&running.progress)
        };
        let fraction = progress_fraction(&running.progress);
        let cancel_disabled = running.cancelling || running.progress.step == Step::Finishing;
        let cancel_btn = button("horizon-import-cancel", tr("Cancel"));
        let cancel_btn = if cancel_disabled {
            crate::widgets::disabled(cancel_btn)
        } else {
            cancel_btn.on_click(cx.listener(|this, _, _, cx| {
                this.cancel_horizon_import();
                cx.notify();
            }))
        };
        div()
            .flex()
            .flex_col()
            .child(title(tr("Importing from Horizon").into()))
            .child(muted(status))
            .child(crate::widgets::progress_bar(fraction, &self.theme))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(cancel_btn)
                    .child(
                        crate::frame::primary("horizon-import-hide", tr("Hide")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.ui.sheet = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
    }

    fn horizon_import_notice_body(&self, notice: &Notice, cx: &mut Context<Self>) -> Div {
        let (heading, detail, label) = match notice {
            Notice::Done(outcome) => (
                tr("Import complete"),
                trf(
                    "Copied {files} files ({size}) from Horizon.",
                    &[
                        ("files", &outcome.files_copied.to_string()),
                        ("size", &storage::format_bytes(outcome.bytes_copied)),
                    ],
                ),
                tr("Done"),
            ),
            Notice::Cancelled => (
                tr("Import cancelled"),
                tr("Nothing was changed. Your Sunrise and Horizon files are untouched.")
                    .to_string(),
                tr("Close"),
            ),
            Notice::Failed(error) => (tr("Import failed"), error.clone(), tr("Close")),
        };
        div()
            .flex()
            .flex_col()
            .child(title(heading.into()))
            .child(muted(detail))
            .child(div().flex().justify_end().child(
                crate::frame::primary("horizon-import-done", label).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.sheets.horizon_import.notice = None;
                        this.ui.sheet = None;
                        cx.notify();
                    },
                )),
            ))
    }
}

fn toast_message(notice: &Notice) -> String {
    match notice {
        Notice::Done(outcome) => trf(
            "Imported {files} files ({size}) from Horizon.",
            &[
                ("files", &outcome.files_copied.to_string()),
                ("size", &storage::format_bytes(outcome.bytes_copied)),
            ],
        ),
        Notice::Cancelled => tr("Horizon import cancelled.").to_string(),
        Notice::Failed(error) => trf("Horizon import failed: {error}", &[("error", error)]),
    }
}

pub(crate) fn preview_items(preview: &Preview) -> String {
    let mut parts = Vec::new();
    if preview.has_worlds {
        parts.push(tr("worlds"));
    }
    if preview.has_packs {
        parts.push(tr("packs"));
    }
    if preview.has_mods {
        parts.push(tr("mods"));
    }
    if preview.has_settings {
        parts.push(tr("settings"));
    }
    match parts.as_slice() {
        [] => tr("worlds, packs, mods, and settings").to_string(),
        [a] => (*a).to_string(),
        [a, b] => trf("{a} and {b}", &[("a", a), ("b", b)]),
        [a, b, c] => trf("{a}, {b}, and {c}", &[("a", a), ("b", b), ("c", c)]),
        [a, b, c, d] => trf(
            "{a}, {b}, {c}, and {d}",
            &[("a", a), ("b", b), ("c", c), ("d", d)],
        ),
        _ => parts.join(", "),
    }
}

pub(crate) fn progress_label(progress: &Progress) -> String {
    match progress.step {
        Step::Scanning => tr("Scanning Horizon files…").to_string(),
        Step::Copying => trf(
            "Copying files ({done} of {total}, {copied} of {size})…",
            &[
                ("done", &progress.files_done.to_string()),
                ("total", &progress.files_total.to_string()),
                ("copied", &storage::format_bytes(progress.bytes_done)),
                ("size", &storage::format_bytes(progress.bytes_total)),
            ],
        ),
        Step::Finishing => tr("Finishing import…").to_string(),
    }
}

pub(crate) fn progress_fraction(progress: &Progress) -> Option<(f32, f32)> {
    match progress.step {
        Step::Scanning => None,
        Step::Copying if progress.bytes_total > 0 => {
            let f =
                (progress.bytes_done as f64 / progress.bytes_total as f64).clamp(0.0, 1.0) as f32;
            Some((f, f))
        }
        Step::Copying if progress.files_total > 0 => {
            let f =
                (progress.files_done as f64 / progress.files_total as f64).clamp(0.0, 1.0) as f32;
            Some((f, f))
        }
        Step::Copying => None,
        Step::Finishing => Some((1.0, 1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(worlds: bool, packs: bool, mods: bool, settings: bool) -> Preview {
        Preview {
            source: sunrise_launcher::data_location::Roots {
                launcher: std::path::PathBuf::new(),
                game: std::path::PathBuf::new(),
                build: std::path::PathBuf::new(),
            },
            total_bytes: 0,
            file_count: 0,
            has_worlds: worlds,
            has_packs: packs,
            has_mods: mods,
            has_settings: settings,
        }
    }

    #[test]
    fn preview_items_uses_conjunctions_for_every_count() {
        assert_eq!(
            preview_items(&preview(false, false, false, false)),
            "worlds, packs, mods, and settings"
        );
        assert_eq!(preview_items(&preview(true, false, false, false)), "worlds");
        assert_eq!(
            preview_items(&preview(true, false, true, false)),
            "worlds and mods"
        );
        assert_eq!(
            preview_items(&preview(true, true, true, false)),
            "worlds, packs, and mods"
        );
        assert_eq!(
            preview_items(&preview(true, true, true, true)),
            "worlds, packs, mods, and settings"
        );
    }
}
