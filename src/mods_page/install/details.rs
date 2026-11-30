//! Copyable progress from the worker and compiler output while the details sheet is open.
use super::*;
use crate::widgets::button::secondary;

pub(super) struct Details {
    title: String,
    history: Vec<String>,
    last_step: InstallProgress,
    reader: Option<Arc<()>>,
    output: Option<Arc<str>>,
    output_complete: bool,
    finished: bool,
}

impl Details {
    pub(super) fn new(profile: &str) -> Self {
        Self {
            title: trf("Mods in {profile}", &[("profile", profile)]),
            history: Vec::new(),
            last_step: InstallProgress::Checking,
            reader: None,
            output: None,
            output_complete: false,
            finished: false,
        }
    }

    pub(super) fn progress(&mut self, step: InstallProgress) {
        if crate::eta::install_stage_key(step) != crate::eta::install_stage_key(self.last_step) {
            let line = stage_label(self.last_step);
            let _ = sunrise_launcher::native_mods::append_log(&line);
            self.history.push(line);
        }
        self.last_step = step;
    }

    pub(super) fn note(&mut self, detail: V2Detail) {
        match detail {
            V2Detail::Download {
                name,
                version,
                size,
            } => {
                let line = trf(
                    "Downloading {mod} {version} ({size})",
                    &[
                        ("mod", &name),
                        ("version", &version),
                        ("size", &sunrise_launcher::storage::format_bytes(size)),
                    ],
                );
                let _ = sunrise_launcher::native_mods::append_log(&line);
                self.history.push(line);
            }
            V2Detail::BuildLog(output) => {
                self.output = Some(output);
                self.output_complete = true;
                self.reader = None;
            }
        }
    }

    pub(super) fn finish(mut self, result: &Result<InstalledBatch, InstallError>) -> Self {
        let last = stage_label(self.last_step);
        let outcome = match result {
            Ok(batch) => batch.failure.as_ref().map_or_else(
                || tr("Finished").into(),
                |failure| sunrise_launcher::launcher_log::scrub(&failure.detail),
            ),
            Err(InstallError::Cancelled | InstallError::Source(SourceError::Cancelled)) => {
                tr("Cancelled").into()
            }
            Err(error) => sunrise_launcher::launcher_log::scrub(&error.to_string()),
        };
        let _ = sunrise_launcher::native_mods::append_log(&last);
        let _ = sunrise_launcher::native_mods::append_log(&outcome);
        self.history.push(last);
        self.history.push(outcome);
        self.finished = true;
        self
    }

    fn text(&self) -> String {
        let mut text = self.history.join("\n");
        if !self.finished {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&stage_label(self.last_step));
        }
        text
    }
}

impl Launcher {
    pub(crate) fn has_mod_install_details(&self) -> bool {
        self.mods.installs.running.is_some() || self.mods.installs.last_details.is_some()
    }

    pub(crate) fn mod_install_details(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let installs = &mut self.mods.installs;
        let (details, progress) = match installs.running.as_mut() {
            Some(run) => {
                if matches!(run.stage, InstallProgress::Building(_)) {
                    Self::read_install_output(&mut run.details, cx);
                }
                (&run.details, stage_fraction(run.stage))
            }
            None => (installs.last_details.as_ref()?, None),
        };
        let output = details.output.as_ref().map(|text| {
            crate::code_box::code_box(
                "install-compiler-output",
                vec![text.to_string().into()],
                Some(145.),
            )
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(tokens::TITLE))
                    .child(details.title.clone()),
            )
            .children(
                progress.map(|fraction| crate::widgets::feedback::progress_bar(Some(fraction))),
            )
            .child(crate::code_box::code_box(
                "install-progress-details",
                vec![details.text().into()],
                Some(125.),
            ))
            .children(output)
            .child(div().flex().justify_end().child(
                secondary("hide-mod-install-details", tr("Keep browsing")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_sheet();
                        cx.notify();
                    },
                )),
            ));
        Some(crate::sheets::frame("mod-install-details", 600., body, cx))
    }

    fn read_install_output(details: &mut Details, cx: &mut Context<Self>) {
        if details.output_complete || details.reader.is_some() {
            return;
        }
        let token = Arc::new(());
        details.reader = Some(token.clone());
        cx.spawn(async move |this, cx| loop {
            let output = cx
                .background_executor()
                .spawn(async {
                    sunrise_launcher::native_mods::live_tail(30)
                        .map(|text| sunrise_launcher::launcher_log::scrub(&text))
                })
                .await;
            let more = this.update(cx, |this, cx| {
                let Some(run) = &mut this.mods.installs.running else {
                    return false;
                };
                let details = &mut run.details;
                if !details
                    .reader
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &token))
                {
                    return false;
                }
                if this.ui.sheet != Some(crate::sheets::Sheet::ModInstallDetails)
                    || !matches!(run.stage, InstallProgress::Building(_))
                {
                    details.reader = None;
                    return false;
                }
                if let Some(output) = output.filter(|text| details.output.as_deref() != Some(text))
                {
                    details.output = Some(output.into());
                    cx.notify();
                }
                true
            });
            if !matches!(more, Ok(true)) {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
        })
        .detach();
    }
}
