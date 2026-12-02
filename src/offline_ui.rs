//! Isolated GPUI dialog for creating offline profiles and verifying the local Prism / Minecraft
//! folder. Follows Sunrise's Night/Dawn tokens and glass_ui primitives with zero network calls.

use super::*;
use crate::frame::{button, primary, Reach as _};
use crate::paint::palette;
use gpui::rgb;
use sunrise_launcher::offline::{self, LocalSource};

/// UI state owned by [`Launcher`] for the offline profile setup dialog.
pub(crate) struct OfflineDialog {
    pub(crate) name_input: line_edit::LineEdit,
    pub(crate) name_focus: FocusHandle,
    pub(crate) error: Option<String>,
    pub(crate) cached_source: Option<LocalSource>,
    pub(crate) cached_java_ok: Option<bool>,
}

impl OfflineDialog {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            name_input: line_edit::LineEdit::new(String::new(), 16, 24),
            name_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            error: None,
            cached_source: None,
            cached_java_ok: None,
        }
    }

    /// Refreshes local Prism / Minecraft folder and Java 25 status off the hot paint path.
    /// Reads only directory markers and Java `release` text files (never spawns processes).
    pub(crate) fn refresh_local_probe(&mut self, configured: Option<&std::path::Path>) {
        self.cached_source = offline::auto_detect_sources(configured).into_iter().next();
        let mut search = Vec::new();
        if let Some(src) = &self.cached_source {
            search.push(src.path.clone());
        }
        if let Some(dir) = configured {
            search.push(dir.to_path_buf());
        }
        let has_java25 = offline::collect_local_java_homes(&search)
            .into_iter()
            .any(|home| sunrise_launcher::java::release_version(&home).is_some_and(|(_, m)| m == 25));
        self.cached_java_ok = Some(has_java25);
    }
}

impl Launcher {
    /// Opens the offline profile dialog and refreshes local Prism / Java status once.
    pub(crate) fn open_offline_dialog(&mut self) {
        self.offline_dialog.error = None;
        self.offline_dialog
            .refresh_local_probe(self.settings.minecraft_dir.as_deref());
        self.sign_in_screen.open = true;
    }

    /// Refreshes cached folder probe when the user chooses a new Minecraft / Prism folder.
    pub(crate) fn on_local_folder_updated(&mut self) {
        self.offline_dialog
            .refresh_local_probe(self.settings.minecraft_dir.as_deref());
    }

    /// Validates and saves the typed offline username, selects it, and resumes Play if requested.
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

    /// Renders the offline profile creation and local Prism folder sheet (Glass and Classic looks).
    pub(crate) fn offline_profile_screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focused = self.offline_dialog.name_focus.is_focused(window);
        let focus = self.offline_dialog.name_focus.clone();
        let to_focus = focus.clone();
        let typed = self.offline_dialog.name_input.text().to_owned();
        let validation = if typed.trim().is_empty() {
            None
        } else {
            Some(offline::validate_username(&typed))
        };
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

        let field_theme = crate::mods::field_theme(self.theme);
        let field_el = crate::frame::input(focused)
            .id("offline-username-input")
            .track_focus(&focus)
            .seen()
            .h(px(tokens::FIELD))
            .px(px(12.))
            .font_family(theme::MONO)
            .text_size(px(tokens::BODY))
            .text_color(rgb(palette().text))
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
        let field_wrapped = line_edit::mouse(field_el, cx, |this| &mut this.offline_dialog.name_input);

        let status_line: Div = if let Some(err) = self.offline_dialog.error.clone() {
            div()
                .text_size(px(tokens::LABEL))
                .text_color(rgb(palette().danger))
                .child(err)
        } else {
            match validation {
                None => div()
                    .text_size(px(tokens::LABEL))
                    .text_color(rgb(palette().muted))
                    .child(tr("3 to 16 characters: English letters, numbers, or underscores.")),
                Some(Ok(valid_name)) => {
                    let uuid = offline::profile::format_uuid(&offline::offline_uuid(&valid_name));
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(tokens::SMALL))
                        .text_color(rgb(palette().muted))
                        .child(trf("Offline UUID: {uuid}", &[("uuid", &uuid)]))
                }
                Some(Err(err)) => div()
                    .text_size(px(tokens::LABEL))
                    .text_color(rgb(palette().danger))
                    .child(err),
            }
        };

        let source_summary = match &self.offline_dialog.cached_source {
            Some(src) => (
                trf(
                    "{kind}: {path}",
                    &[
                        ("kind", tr(src.kind_label())),
                        ("path", &src.path.display().to_string()),
                    ],
                ),
                palette().text,
            ),
            None => (
                tr("No Prism Launcher or .minecraft folder detected yet. Choose your local folder before playing.")
                    .to_string(),
                palette().warning,
            ),
        };
        let java_note = match self.offline_dialog.cached_java_ok {
            Some(true) => tr("Local Java 25 detected for resource preparation."),
            Some(false) => {
                tr("Local Java 25 not detected yet (checked Prism java/ and system paths).")
            }
            None => tr("Checking local Java 25…"),
        };

        let folder_panel = div()
            .p(px(14.))
            .rounded(tokens::r(tokens::R_CARD))
            .border_1()
            .border_color(rgb(palette().divider))
            .bg(rgb(palette().background))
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
                            .text_color(rgb(palette().text))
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
                    .text_color(rgb(source_summary.1))
                    .child(source_summary.0),
            )
            .child(
                div()
                    .text_size(px(tokens::SMALL))
                    .text_color(rgb(palette().muted))
                    .child(java_note),
            );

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
                            .text_color(rgb(palette().muted))
                            .child(tr("Offline profile")),
                    )
                    .child(crate::sheets::title(title_text.into())),
            )
            .child(
                div()
                    .text_size(px(tokens::BODY))
                    .text_color(rgb(palette().text))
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
                            .text_color(rgb(palette().text))
                            .child(tr("Player name")),
                    )
                    .child(field_wrapped)
                    .child(status_line),
            )
            .child(folder_panel)
            .child(actions);

        if crate::glass_ui::on() {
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
}
