//! The game-build chooser under Home's build button, and the profile menu beside it.

use super::*;

/// The latest published build on `line`, or the latest installed one when offline.
fn channel_switch_target_for_line<'a>(
    line: &instances::GameLine,
    channel: instances::Channel,
    releases: &'a [Release],
    installed: &'a [String],
    known_nightly: Option<&'a String>,
) -> Option<&'a String> {
    channel
        .builds_for_line(line, releases)
        .next()
        .map(|release| &release.tag)
        .or_else(|| match channel {
            instances::Channel::Nightly => {
                known_nightly.filter(|tag| instances::GameLine::of_tag(tag).as_ref() == Some(line))
            }
            _ => instances::newest_installed_for_line(line, channel, installed),
        })
}

fn channel_switch_request(
    line: &instances::GameLine,
    channel: instances::Channel,
    releases: &[Release],
    installed: &[String],
    known_nightly: Option<&String>,
) -> Option<(String, sunrise_launcher::browser::sunrise::BuildChoice)> {
    let target = channel_switch_target_for_line(line, channel, releases, installed, known_nightly)?;
    Some((
        target.clone(),
        sunrise_launcher::browser::sunrise::BuildChoice::Follow(channel),
    ))
}

impl Launcher {
    pub(super) fn channel_switch_target_for_line(
        &self,
        line: &instances::GameLine,
        channel: instances::Channel,
    ) -> Option<String> {
        channel_switch_target_for_line(
            line,
            channel,
            self.game_releases(),
            &self.installed,
            self.known_nightly_for_line(line),
        )
        .cloned()
    }

    pub(super) fn switch_channel(&mut self, channel: instances::Channel) {
        let line = self
            .selected_instance()
            .map(|profile| profile.game_line.clone())
            .unwrap_or_else(instances::GameLine::legacy);
        self.begin_channel_switch(&line, channel);
    }

    pub(super) fn switch_channel_for_line(
        &mut self,
        line: instances::GameLine,
        channel: instances::Channel,
        cx: &mut Context<Self>,
    ) {
        self.begin_channel_switch(&line, channel);
        cx.notify();
    }

    fn begin_channel_switch(&mut self, line: &instances::GameLine, channel: instances::Channel) {
        let Some((target, choice)) = channel_switch_request(
            line,
            channel,
            self.game_releases(),
            &self.installed,
            self.known_nightly_for_line(line),
        ) else {
            return;
        };
        self.begin_switch(target, Some(choice));
    }

    pub(super) fn build_sheet(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(instance) = self.selected_instance() else {
            return div().id("alt-build");
        };
        let pinned = instance.version.clone();
        let plays = self.version_of(instance).cloned();
        let status = if pinned.is_some() {
            Some(tr("Stays on this build"))
        } else if plays.is_none() {
            let signed_in = self.accounts.selected().is_some()
                || sunrise_launcher::developer_offline::selected();
            Some(if signed_in {
                tr("Not installed yet")
            } else {
                tr("Installs after you sign in")
            })
        } else {
            None
        };
        let profile_line = instance.game_line.clone();
        let lines = backend::available_game_lines_with(
            self.game_releases(),
            &self.installed,
            &self.installed_lines,
            Some(&profile_line),
        );
        let browsed_line = self
            .ui
            .sheets
            .build_menu_line
            .clone()
            .filter(|line| lines.contains(line))
            .unwrap_or_else(|| profile_line.clone());
        let on_profile_line = browsed_line == profile_line;
        let playing_target = self.profile_target(instance);
        let active_channel = playing_target
            .as_deref()
            .and_then(instances::Channel::of_build);
        let waits_for_stable = on_profile_line
            && instance.channel == instances::Channel::Stable
            && !self.stable_available_for_line(&browsed_line);
        let follows = (on_profile_line && pinned.is_none())
            .then_some(following_now(instance.channel, waits_for_stable));
        let is_pack = instance.kind == instances::Kind::Pack;
        let option = |id: &'static str, on: bool, head: String, sub: String| {
            div()
                .id(id)
                .reach()
                .flex()
                .gap(px(12.))
                .p(px(10.))
                .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(palette().selected)))
                .child(
                    div()
                        .mt(px(3.))
                        .size(px(14.))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(if on {
                            palette().accent
                        } else {
                            palette().muted
                        }))
                        .when(on, |d| d.bg(rgb(palette().accent))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(tokens::BODY)).child(head))
                        // Plain text: the whole option is the button, nothing in it selects.
                        .child(
                            div()
                                .text_size(px(tokens::SMALL))
                                .text_color(rgb(palette().muted))
                                .child(sub),
                        ),
                )
        };
        use instances::Channel;
        let mut list = div().flex().flex_col().gap(px(2.));
        for (id, channel, unavailable) in [
            (
                "alt-build-stable",
                Channel::Stable,
                tr("No Stable build yet."),
            ),
            (
                "alt-build-nightly",
                Channel::Nightly,
                tr("No Nightly build yet."),
            ),
            ("alt-build-dev", Channel::Dev, tr("No Dev build yet.")),
        ] {
            let selected = follows == Some(channel);
            // Updating a channel already in use is the job of Update game, not this row.
            let current = selected && active_channel == Some(channel) && plays.is_some();
            let tag = if current {
                playing_target.clone()
            } else {
                self.channel_switch_target_for_line(&browsed_line, channel)
            };
            // Stable says its version; every row says when its build came out.
            let version = tag.as_deref().and_then(|tag| {
                let (_, version) = channel_build(tag)?;
                Some(match (channel, self.build_when(tag)) {
                    (Channel::Stable, Some(when)) => trf(
                        "{version} · {when}",
                        &[("version", &version), ("when", &when)],
                    ),
                    (Channel::Stable, None) => version,
                    (_, when) => when.unwrap_or(version),
                })
            });
            let unavailable_row = is_pack || version.is_none();
            // A Stable profile plays Nightly until Stable has a build; say so on the row it
            // will move to, rather than marking a row that can't play.
            let unavailable = if channel == Channel::Stable && waits_for_stable && pinned.is_none()
            {
                tr("No Stable build yet. Plays Nightly until there is one.")
            } else {
                unavailable
            };
            let click_line = browsed_line.clone();
            list = list.child(
                option(
                    id,
                    selected,
                    latest_name(channel).into(),
                    version.unwrap_or_else(|| unavailable.into()),
                )
                .when(unavailable_row, |d| d.opacity(0.5))
                .when(unavailable_row || current, |d| {
                    d.cursor_default().tab_stop(false)
                })
                .when(!unavailable_row && !current, |d| {
                    d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.switch_channel_for_line(click_line.clone(), channel, cx);
                    }))
                }),
            );
        }
        let open_line = browsed_line.clone();
        list = list.child(
            option(
                "alt-build-keep",
                pinned.is_some(),
                tr("A specific version…").into(),
                match &pinned {
                    Some(tag) => build_name(tag),
                    None => tr("Pick one build and keep it until you change this.").into(),
                },
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_versions_for_line(Some(open_line.clone()), cx);
            })),
        );
        // Only the choices scroll when the window is short: the heading and an error stay in
        // view (#184).
        let choices = div()
            .id("alt-build-choices")
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&crate::frame::scrolls("build-list"))
            .children(status.map(muted))
            .child(list);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(build_line_picker(&lines, &browsed_line, cx))
            .child(
                div()
                    .flex_none()
                    .text_size(px(tokens::CAPTION))
                    .text_color(rgb(palette().muted))
                    .child(tr("GAME BUILD")),
            )
            .child(choices)
            .children(self.ui.sheets.error.clone().map(|error| {
                build_menu_error(error, |whole| {
                    button("alt-build-error-details", tr("Details")).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.open_notice(whole.clone(), None);
                            cx.notify();
                        },
                    ))
                })
            }));
        // A popover under Home's build picker: the scrim is clear.
        let at = self.ui.home.chooser_at();
        self.popover(("alt-build", "alt-build-body"), body, at, cx)
    }

    /// The selected profile's options, under Home's menu button: Sunrise Extras (here only, no
    /// longer in the build chooser) and the profile's folder.
    pub(super) fn profile_menu(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(instance) = self.selected_instance() else {
            return div().id("alt-profile-menu");
        };
        let home = instance.home.clone();
        let resolved = self
            .version_of(instance)
            .map(|tag| backend::builtins::resolve(&backend::version_dir(tag), &home))
            .unwrap_or_default();
        let mut body = div().flex().flex_col().gap(px(10.));
        if let Some(error) = resolved.error {
            body = body.child(extras_error(error, cx));
        } else if resolved.extras.is_empty() {
            body = body.child(extras_placeholder().px(px(10.)));
        } else {
            // Only the extras list scrolls when the window is short: the heading and the
            // profile folder row stay in view, matching build_sheet and account_menu.
            body = body
                .child(
                    div()
                        .flex_none()
                        .px(px(10.))
                        .text_size(px(tokens::CAPTION))
                        .text_color(rgb(palette().muted))
                        .child(tr("SUNRISE EXTRAS")),
                )
                .child(extras_list(resolved.extras, &home, cx));
        }
        let folder = div()
            .id("alt-profile-folder")
            .reach()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(10.))
            .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(palette().hover)))
            .child(crate::glass_ui::icon(
                "folder-01",
                16.,
                rgb(palette().text).into(),
            ))
            .child(
                div()
                    .text_size(px(tokens::BODY))
                    .child(tr("Open profile folder")),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.close_sheet();
                crate::toast::open(cx, &home);
                cx.notify();
            }));
        let body = body
            .child(div().flex_none().h(px(1.)).bg(rgb(palette().line)))
            .child(folder);
        let at = self.ui.home.menu_at();
        self.popover(("alt-profile-menu", "alt-profile-menu-body"), body, at, cx)
    }

    /// A popover under one of Home's controls, its top left at `at`: a clear layer that a
    /// press outside closes, and `body` on a raised plate inside the window. `ids`: the
    /// layer's and the plate's.
    fn popover(
        &mut self,
        (layer, plate): (&'static str, &'static str),
        body: Div,
        (left, top): (f32, f32),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let width = 372_f32.min(self.window_width - 24.);
        div()
            .id(layer)
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Right, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation()
            })
            .on_mouse_down(MouseButton::Middle, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation()
            })
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.close_sheet();
                    cx.notify();
                }),
            )
            .child(
                body.id(plate)
                    .absolute()
                    // Never taller than the room under the picker: the choices scroll.
                    .max_h(px((self.window_height - top - 12.).max(120.)))
                    .overflow_hidden()
                    // Inside the window, however narrow it is.
                    .left(px(left.min(self.window_width - width - 12.).max(12.)))
                    .top(px(top))
                    .w(px(width))
                    .p(px(14.))
                    .rounded(crate::tokens::r(crate::tokens::R_CARD))
                    .border_1()
                    // The soft edge every sheet and picker has, not a light outline.
                    .border_color(rgb(palette().divider))
                    .bg(rgb(palette().raised))
                    .text_color(rgb(palette().text))
                    .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                        cx.stop_propagation()
                    }),
            )
    }
}

pub(super) fn line_chip(
    id: ElementId,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let p = palette();
    div()
        .id(id)
        .reach_edge()
        .flex_none()
        .px(px(10.))
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        .border_1()
        .border_color(if active {
            crate::frame::c(p.text)
        } else {
            p.input_edge()
        })
        .bg(rgb(if active { p.text } else { p.field }))
        .text_color(rgb(if active { p.background } else { p.text }))
        .text_size(px(tokens::SMALL))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(rgb(p.hover))))
        .child(label.into())
}

fn build_line_picker(
    lines: &[instances::GameLine],
    browsed: &instances::GameLine,
    cx: &mut Context<Launcher>,
) -> Div {
    let mut row = div().flex().flex_wrap().gap(px(6.));
    for line in lines {
        let active = line == browsed;
        let pick = line.clone();
        let id = ElementId::Name(format!("alt-build-line-{}", line.as_str()).into());
        row = row.child(
            line_chip(id, line.as_str().to_owned(), active).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.ui.sheets.build_menu_line = Some(pick.clone());
                    cx.notify();
                },
            )),
        );
    }
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(tokens::CAPTION))
                .text_color(rgb(palette().muted))
                .child(tr("MINECRAFT VERSION")),
        )
        .child(row)
}

/// Sunrise Extras' switch, shown off and dim when the selected build has no staged built-ins.
fn extras_placeholder() -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .opacity(0.5)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(px(tokens::BODY)).child(tr("Sunrise Extras")))
                .child(
                    div()
                        .text_size(px(tokens::SMALL))
                        .text_color(rgb(palette().muted))
                        .child(tr(
                            "Sunrise’s additions on top of vanilla. This switch arrives with the build that supports it.",
                        )),
                ),
        )
        .child(extra_switch_pill(false, true))
}

fn extras_error(error: String, cx: &mut Context<Launcher>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(10.))
        .child(
            div()
                .text_size(px(tokens::CAPTION))
                .text_color(rgb(palette().muted))
                .child(tr("SUNRISE EXTRAS")),
        )
        .child(build_menu_error(error, |whole| {
            button("alt-extras-error-details", tr("Details")).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.open_notice(whole.clone(), None);
                    cx.notify();
                },
            ))
        }))
}

fn extra_switch_pill(on: bool, locked: bool) -> Div {
    let knob = div().size(px(14.)).rounded_full().bg(rgb(if on {
        palette().background
    } else {
        palette().muted
    }));
    div()
        .mt(px(2.))
        .flex_none()
        .w(px(34.))
        .h(px(20.))
        .px(px(2.))
        .flex()
        .items_center()
        .when(on, |d| d.justify_end().bg(rgb(palette().text)))
        .when(!on, |d| d.justify_start())
        .rounded_full()
        .border_1()
        .border_color(rgb(if on { palette().text } else { palette().line }))
        .when(locked, |d| d.opacity(0.5))
        .child(knob)
}

fn extras_list(
    rows: Vec<backend::builtins::ExtraRow>,
    home: &std::path::Path,
    cx: &mut Context<Launcher>,
) -> Stateful<Div> {
    let mut list = div()
        .id("alt-profile-extras")
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&crate::frame::scrolls("profile-extras"));
    for (index, row) in rows.into_iter().enumerate() {
        let locked = !row.required_by.is_empty();
        let subtitle = if locked {
            Some(trf(
                "Required by {mods}",
                &[("mods", &row.required_by.join(", "))],
            ))
        } else {
            row.description.clone()
        };
        let mut item = div()
            .id(("alt-extra", index))
            .flex_none()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .p(px(10.))
            .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(tokens::BODY)).child(row.name))
                    .children(subtitle.map(|text| {
                        div()
                            .text_size(px(tokens::SMALL))
                            .text_color(rgb(palette().muted))
                            .child(text)
                    })),
            )
            .child(extra_switch_pill(row.enabled, locked));
        if locked {
            item = item.cursor_default();
        } else {
            let row_home = home.to_owned();
            let row_id = row.id;
            let next = !row.enabled;
            item = item
                .reach()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(palette().hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Err(err) = backend::builtins::set_enabled(&row_home, &row_id, next) {
                        this.open_notice(err.to_string(), None);
                    } else {
                        this.mods_refresh();
                    }
                    cx.notify();
                }));
        }
        list = list.child(item);
    }
    list
}

/// The pinned preview has room for two lines. Every error can open in the scrollable notice.
pub(super) fn build_menu_error(
    error: String,
    details: impl FnOnce(String) -> Stateful<Div>,
) -> Div {
    div()
        .flex_none()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_ellipsis()
                .text_color(rgb(palette().danger))
                .text_size(px(tokens::SMALL))
                .child(error.clone()),
        )
        .child(details(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool, nightly: Option<&str>) -> Release {
        Release {
            tag: tag.into(),
            name: String::new(),
            body: String::new(),
            date: String::new(),
            time: String::new(),
            published_at: String::new(),
            asset: Some(("sunrise.tar.gz".into(), 1)),
            prerelease,
            nightly: nightly.map(str::to_owned),
            target_commitish: None,
            indexed: None,
        }
    }

    #[test]
    fn channel_switch_target_stays_on_profile_game_line_online_and_offline() {
        let l263 = instances::GameLine::parse("26.3").unwrap();
        let l264 = instances::GameLine::parse("26.4").unwrap();
        let releases = [
            release("26.4-0.1.0", false, None),
            release(
                "nightly-26.4-2026-12-20-1a2b3c4",
                false,
                Some("nightly-26.4"),
            ),
            release(
                "dev-26.4-2026-12-20-1a2b3c4",
                true,
                Some("dev-26.4-2026-12-20-1a2b3c4"),
            ),
        ];
        let installed: Vec<String> = releases.iter().map(|r| r.tag.clone()).collect();
        let nightly_264 = "nightly-26.4-2026-12-20-1a2b3c4".to_owned();
        let nightly_263 = "nightly-2026-12-19-0c02067".to_owned();

        for ch in [
            instances::Channel::Stable,
            instances::Channel::Nightly,
            instances::Channel::Dev,
        ] {
            assert_eq!(
                channel_switch_target_for_line(
                    &l263,
                    ch,
                    &releases,
                    &installed,
                    Some(&nightly_264)
                ),
                None
            );
            assert_eq!(
                channel_switch_target_for_line(&l263, ch, &[], &installed, Some(&nightly_264)),
                None
            );
            assert!(channel_switch_target_for_line(
                &l264,
                ch,
                &releases,
                &installed,
                Some(&nightly_264),
            )
            .is_some());
        }
        assert_eq!(
            channel_switch_target_for_line(
                &l263,
                instances::Channel::Nightly,
                &[],
                &installed,
                Some(&nightly_263),
            ),
            Some(&nightly_263)
        );
    }

    #[test]
    fn dynamic_lines_and_cross_line_channel_targets_cover_each_game_line() {
        use instances::{Channel, GameLine};
        use sunrise_launcher::browser::sunrise::BuildChoice;
        let l263 = GameLine::parse("26.3").unwrap();
        let l264 = GameLine::parse("26.4").unwrap();
        let l2641 = GameLine::parse("26.4.1").unwrap();
        let releases = [
            release("26.4.1-0.1.0", false, None),
            release(
                "nightly-26.4.1-2026-12-21-3c4d5e6",
                false,
                Some("nightly-26.4.1"),
            ),
            release(
                "dev-26.4.1-2026-12-21-4d5e6f7",
                true,
                Some("dev-26.4.1-2026-12-21-4d5e6f7"),
            ),
            release("26.4-0.1.0", false, None),
            release(
                "nightly-26.4-2026-12-20-1a2b3c4",
                false,
                Some("nightly-26.4"),
            ),
            release(
                "dev-26.4-2026-12-20-2b3c4d5",
                true,
                Some("dev-26.4-2026-12-20-2b3c4d5"),
            ),
            release("26.3-0.1.0", false, None),
            release("nightly-2026-12-19-0c02067", false, Some("nightly")),
            release(
                "dev-2026-12-19-7cfdf81",
                true,
                Some("dev-2026-12-19-7cfdf81"),
            ),
        ];

        assert_eq!(
            backend::available_game_lines(&releases, &[], Some(&l263)),
            vec![l2641.clone(), l264.clone(), l263.clone()]
        );

        for (line, ch, expected) in [
            (&l263, Channel::Stable, "26.3-0.1.0"),
            (&l263, Channel::Nightly, "nightly-2026-12-19-0c02067"),
            (&l263, Channel::Dev, "dev-2026-12-19-7cfdf81"),
            (&l264, Channel::Stable, "26.4-0.1.0"),
            (&l264, Channel::Nightly, "nightly-26.4-2026-12-20-1a2b3c4"),
            (&l264, Channel::Dev, "dev-26.4-2026-12-20-2b3c4d5"),
            (&l2641, Channel::Stable, "26.4.1-0.1.0"),
            (
                &l2641,
                Channel::Nightly,
                "nightly-26.4.1-2026-12-21-3c4d5e6",
            ),
            (&l2641, Channel::Dev, "dev-26.4.1-2026-12-21-4d5e6f7"),
        ] {
            assert_eq!(
                channel_switch_target_for_line(line, ch, &releases, &[], None).map(String::as_str),
                Some(expected)
            );
            assert!(matches!(
                channel_switch_request(line, ch, &releases, &[], None),
                Some((tag, BuildChoice::Follow(got))) if tag == expected && got == ch
            ));
        }

        let no_dev_2641 = &releases[..2];
        assert!(channel_switch_request(&l2641, Channel::Dev, no_dev_2641, &[], None).is_none());
    }
}
