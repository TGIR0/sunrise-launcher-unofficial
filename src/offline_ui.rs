//! Isolated GPUI dialog for creating offline profiles and checking the local Prism / Minecraft
//! folder. Follows Sunrise's Glass and Classic tokens with zero network calls.

use super::*;
use crate::frame::{button, primary, Reach as _};
use crate::paint::palette;
use gpui::rgb;
use std::path::{Path, PathBuf};
use sunrise_launcher::offline::{self, LocalSource};

pub(crate) struct OfflineDialog {
    pub(crate) name_input: line_edit::LineEdit,
    pub(crate) name_focus: FocusHandle,
    pub(crate) error: Option<String>,
    cached_source_key: Option<PathBuf>,
    pub(crate) cached_source: Option<LocalSource>,
    pub(crate) cached_java_ok: Option<bool>,
    cached_java_major: i64,
    cached_mc_version: Option<String>,
    cached_version_ok: Option<bool>,
    needs_probe: bool,
    probe_gen: u64,
}

impl OfflineDialog {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            name_input: line_edit::LineEdit::new(String::new(), 16, 24),
            name_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            error: None,
            cached_source_key: None,
            cached_source: None,
            cached_java_ok: None,
            cached_java_major: 25,
            cached_mc_version: None,
            cached_version_ok: None,
            needs_probe: false,
            probe_gen: 0,
        }
    }

    /// Returns the cached classification for `configured`, scanning disk only when the path changes.
    pub(crate) fn source_for(&mut self, configured: Option<&Path>) -> Option<&LocalSource> {
        let key = configured.map(Path::to_path_buf);
        if self.cached_source_key != key {
            self.cached_source_key = key.clone();
            self.cached_source = key.as_deref().and_then(offline::classify_local_source);
        }
        self.cached_source.as_ref()
    }
}

impl Launcher {
    fn selected_java_major(&self) -> i64 {
        self.selected()
            .map(|tag| offline::java_major_for(&backend::version_dir(tag)))
            .unwrap_or(25)
    }

    fn selected_mc_version(&self) -> Option<String> {
        self.selected()
            .and_then(|tag| offline::minecraft_version_for(&backend::version_dir(tag)))
    }

    pub(crate) fn open_offline_dialog(&mut self) {
        self.offline_dialog.error = None;
        self.offline_dialog.cached_java_major = self.selected_java_major();
        self.offline_dialog.cached_mc_version = self.selected_mc_version();
        self.offline_dialog.cached_java_ok = None;
        self.offline_dialog.cached_version_ok = None;
        self.offline_dialog.needs_probe = true;
        self.sign_in_screen.open = true;
    }

    pub(crate) fn on_local_folder_updated(&mut self, cx: &mut Context<Self>) {
        self.offline_dialog.cached_source_key = None;
        self.offline_dialog.cached_source = None;
        self.offline_dialog.cached_version_ok = None;
        self.start_local_probe(cx);
    }

    fn start_local_probe(&mut self, cx: &mut Context<Self>) {
        let configured = self.settings.minecraft_dir.clone();
        let major = self.selected_java_major();
        let mc_version = self.selected_mc_version();
        self.offline_dialog.cached_java_major = major;
        self.offline_dialog.cached_mc_version = mc_version.clone();
        self.offline_dialog.cached_java_ok = None;
        self.offline_dialog.cached_version_ok = None;
        self.offline_dialog.needs_probe = false;
        self.offline_dialog.probe_gen = self.offline_dialog.probe_gen.wrapping_add(1);
        let gen = self.offline_dialog.probe_gen;
        let configured_for_key = configured.clone();

        let task = cx.background_executor().spawn(async move {
            let source = offline::auto_detect_sources(configured.as_deref())
                .into_iter()
                .next();
            let version_ok = match (&source, &mc_version) {
                (Some(src), Some(ver)) => Some(offline::has_minecraft_version(src, ver)),
                _ => None,
            };
            let mut search = Vec::new();
            if let Some(src) = &source {
                search.push(src.path.clone());
            }
            if let Some(dir) = configured {
                search.push(dir);
            }
            let has_java = offline::collect_local_java_homes(&search)
                .into_iter()
                .any(|home| {
                    sunrise_launcher::java::release_version(&home)
                        .is_some_and(|(_, m)| i64::from(m) == major)
                });
            (source, has_java, version_ok)
        });

        cx.spawn(async move |this, cx| {
            let (source, has_java, version_ok) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.offline_dialog.probe_gen != gen {
                    return;
                }
                this.offline_dialog.cached_source_key = configured_for_key;
                this.offline_dialog.cached_source = source;
                this.offline_dialog.cached_java_ok = Some(has_java);
                this.offline_dialog.cached_version_ok = version_ok;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn submit_offline_profile(&mut self) {
        if self.account_locked() {
            self.say_account_locked();
            return;
        }
        let typed = self.offline_dialog.name_input.text().to_owned();
        match offline::add_profile(&typed) {
            Ok(account) => {
                self.offline_dialog.error = None;
                self.offline_dialog.name_input.set(String::new());
                self.accounts = Accounts::load();
                self.auth_status
                    .insert(account.uuid.clone(), offline::offline_status());
                self.load_profile_heads();
                self.owner = Some(true);
                self.sign_in_screen.open = false;
                self.client_error = None;
                if !self.settings.owner_notice_seen {
                    self.settings.owner_notice_seen = true;
                    self.save_settings();
                }
                if let Some(mut intent) = self.ui.after_sign_in.take().filter(|asked| {
                    account_chip::plays_after_sign_in(
                        Some(asked.instance.clone()),
                        self.selected_instance().map(|i| i.id.as_str()),
                    )
                }) {
                    intent.account = Some(account.uuid.clone());
                    self.resume_play(intent);
                }
            }
            Err(err) => {
                self.offline_dialog.error = Some(err);
            }
        }
    }

    fn offline_name_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.offline_dialog.name_focus.is_focused(window);
        let focus = self.offline_dialog.name_focus.clone();
        let to_focus = focus.clone();
        let field_theme = crate::mods::field_theme(self.theme);
        let field_el = crate::frame::input(focused)
            .id("offline-username-input")
            .track_focus(&focus)
            .seen()
            .h(px(tokens::FIELD))
            .px(px(12.))
            .font_family(theme::MONO)
            .text_size(px(tokens::BODY))
            .text_color(if crate::glass_ui::on() {
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::FULL)
            } else {
                rgb(palette().text).into()
            })
            .cursor_text()
            .child(line_edit::content(
                &self.offline_dialog.name_input,
                &field_theme,
                focused,
                false,
                false,
                tr("Player name (e.g. Steve)"),
            ))
            .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                window.focus(&to_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.offline_dialog.name_input, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => {
                        window.blur(cx);
                        this.close_owner_screen();
                    }
                    line_edit::Key::Enter => {
                        this.submit_offline_profile();
                    }
                    line_edit::Key::Edited => {
                        this.offline_dialog.error = None;
                    }
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(field_el, cx, |this| &mut this.offline_dialog.name_input)
    }

    fn offline_status_line(&self, glass: bool) -> Div {
        let muted_color = if glass {
            crate::glass_ui::white(sunrise_launcher_theme::glass::ink::QUIET)
        } else {
            rgb(palette().muted).into()
        };
        if let Some(err) = self.offline_dialog.error.clone() {
            return div()
                .text_size(px(tokens::LABEL))
                .text_color(rgb(palette().danger))
                .child(err);
        }
        let typed = self.offline_dialog.name_input.text();
        if typed.trim().is_empty() {
            return div()
                .text_size(px(tokens::LABEL))
                .text_color(muted_color)
                .child(tr("3 to 16 characters: English letters, numbers, or underscores."));
        }
        match offline::validate_username(typed) {
            Ok(valid_name) => {
                let uuid = offline::profile::format_uuid(&offline::offline_uuid(&valid_name));
                div()
                    .font_family(theme::MONO)
                    .text_size(px(tokens::SMALL))
                    .text_color(muted_color)
                    .child(trf("Offline UUID: {uuid}", &[("uuid", &uuid)]))
            }
            Err(err) => div()
                .text_size(px(tokens::LABEL))
                .text_color(rgb(palette().danger))
                .child(err),
        }
    }

    fn offline_folder_panel(&self, glass: bool, cx: &mut Context<Self>) -> Div {
        let major_s = self.offline_dialog.cached_java_major.to_string();
        let (text_color, muted_color, warn_color) = if glass {
            (
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::FULL),
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::QUIET),
                rgb(palette().warning).into(),
            )
        } else {
            (
                rgb(palette().text).into(),
                rgb(palette().muted).into(),
                rgb(palette().warning).into(),
            )
        };
        let source_summary = match (
            &self.offline_dialog.cached_source,
            self.offline_dialog.cached_version_ok,
            &self.offline_dialog.cached_mc_version,
        ) {
            (Some(src), Some(false), Some(ver)) => (
                trf(
                    "{kind} found, but Minecraft {version} is missing there: {path}",
                    &[
                        ("kind", tr(src.kind_label())),
                        ("version", ver),
                        ("path", &src.path.display().to_string()),
                    ],
                ),
                warn_color,
            ),
            (Some(src), _, _) => (
                trf(
                    "{kind}: {path}",
                    &[
                        ("kind", tr(src.kind_label())),
                        ("path", &src.path.display().to_string()),
                    ],
                ),
                text_color,
            ),
            (None, _, _) => (
                tr("No Prism Launcher or .minecraft folder detected yet. Choose your local folder before playing.")
                    .to_string(),
                warn_color,
            ),
        };
        let java_note = match self.offline_dialog.cached_java_ok {
            Some(true) => trf(
                "Local Java {major} detected for resource preparation.",
                &[("major", &major_s)],
            ),
            Some(false) => trf(
                "Local Java {major} not detected yet (checked Prism java/ and system paths).",
                &[("major", &major_s)],
            ),
            None => trf("Checking local Java {major}…", &[("major", &major_s)]),
        };
        let panel = if glass {
            div()
                .p(px(14.))
                .rounded(px(crate::glass_ui::rad(
                    sunrise_launcher_theme::glass::radius::POPOVER,
                )))
                .bg(crate::glass_ui::white(0.045))
        } else {
            div()
                .p(px(14.))
                .rounded(tokens::r(tokens::R_CARD))
                .border_1()
                .border_color(rgb(palette().divider))
                .bg(rgb(palette().background))
        };
        panel
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(tokens::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_color)
                            .child(tr("Local game files (zero Mojang downloads)")),
                    )
                    .child(
                        button("offline-choose-folder", tr("Choose folder…")).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.choose_folder(cx);
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(tokens::SMALL))
                    .text_color(source_summary.1)
                    .child(source_summary.0),
            )
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(muted_color)
                    .child(java_note),
            )
    }

    fn offline_card_shell(glass: bool, card_body: Div) -> Stateful<Div> {
        if glass {
            let card = crate::glass_ui::dialog_plate(sunrise_launcher_theme::glass::radius::MODAL)
                .id("owner-card")
                .occlude()
                .w(px(540.))
                .max_w_full()
                .max_h_full()
                .overflow_y_scroll()
                .track_scroll(&crate::frame::scrolls("sign-in"))
                .p(px(28.))
                .child(card_body);
            return div()
                .id("owner-gate")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .occlude()
                .child(crate::glass_ui::scrim_backdrop())
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(crate::glass_ui::scrim()),
                )
                .child(card);
        }
        let card = div()
            .id("owner-card")
            .w(px(580.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&crate::frame::scrolls("sign-in"))
            .p(px(28.))
            .rounded(tokens::r(tokens::R_PANEL))
            .border_1()
            .border_color(rgb(palette().line))
            .bg(rgb(palette().raised))
            .text_color(rgb(palette().text))
            .child(card_body);
        div()
            .id("owner-gate")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(palette().scrim())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(card)
    }

    pub(crate) fn offline_profile_screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.offline_dialog.needs_probe {
            self.start_local_probe(cx);
        }
        let glass = crate::glass_ui::on();
        let has_accounts = !self.accounts.accounts.is_empty();
        let for_play = self.ui.after_sign_in.is_some();
        let title_text = if has_accounts && !for_play {
            tr("Add offline profile")
        } else {
            tr("Create offline profile")
        };
        let submit_label = if for_play {
            tr("Create and play")
        } else {
            tr("Add profile")
        };
        let (text_color, muted_color, body_color) = if glass {
            (
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::FULL),
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::QUIET),
                crate::glass_ui::white(sunrise_launcher_theme::glass::ink::BODY),
            )
        } else {
            (
                rgb(palette().text).into(),
                rgb(palette().muted).into(),
                rgb(palette().text).into(),
            )
        };
        let heading = if glass {
            div()
                .font_family(sunrise_launcher_theme::glass::DISPLAY_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(28.))
                .line_height(px(35.))
                .text_color(text_color)
                .child(title_text)
        } else {
            crate::sheets::title(title_text.into())
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(
                primary("offline-create-profile", submit_label).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.submit_offline_profile();
                        cx.notify();
                    },
                )),
            )
            .child(button("offline-not-now", tr("Not now")).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.close_owner_screen();
                    cx.notify();
                },
            )));

        let field_wrapped = self.offline_name_field(window, cx);
        let status_line = self.offline_status_line(glass);
        let folder_panel = self.offline_folder_panel(glass, cx);
        let card_body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(tokens::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted_color)
                            .child(tr("Offline profile")),
                    )
                    .child(heading),
            )
            .child(
                div()
                    .text_size(px(tokens::BODY))
                    .text_color(body_color)
                    .child(tr(
                        "Play offline using your own local Prism Launcher or Minecraft files. Nothing is downloaded from Mojang.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(tokens::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_color)
                            .child(tr("Player name")),
                    )
                    .child(field_wrapped)
                    .child(status_line),
            )
            .child(folder_panel)
            .child(actions);

        Self::offline_card_shell(glass, card_body)
    }
}
