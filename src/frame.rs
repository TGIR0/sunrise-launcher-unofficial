//! The launcher frame owns navigation and the single launch transaction. Backends still
//! own the on-disk formats, Microsoft device flow, preparation and process lifecycle.
use super::*;
use crate::paint::palette;
use crate::sheets::Sheet;
use gpui::{rgb, AnimationExt};

mod page;
mod play;
mod title_bar;
pub(crate) use crate::widgets::focus::Reach;
use crate::widgets::scrolls::scrolls_begin;
pub(crate) use page::{Page, ProfileRows, State};

/// How opaque the top bar and sidebar stand over a whole-window background.
pub(crate) const WINDOW_CHROME: f32 = 0.78;
/// How opaque the page's panel stands over a whole-window background: enough for bare
/// headings to read, little enough that the picture still shows through.
const WINDOW_PANE: f32 = 0.20;

impl Launcher {
    /// Whether the background picture (or the theme's scene) stands behind the whole window
    /// instead of in Home's banner.
    pub(crate) fn wallpaper(&self) -> bool {
        self.settings.window_background()
    }

    /// Shows `page`, remembering the one left so Back returns to it.
    pub(super) fn navigate(&mut self, page: Page) {
        if page != self.ui.page {
            let from = self.ui.page;
            self.ui.remember(from);
        }
        self.open_page(page);
    }

    /// Back: shows the page navigated away from last. Returns whether there was one.
    pub(super) fn go_back(&mut self) -> bool {
        // A mod's or pack's page has its own way back (a dependency returns to the mod it was
        // opened from); the rest of the time Back is the history.
        if self.ui.page.is_details() && self.details_go_back() {
            return true;
        }
        let Some(page) = self.ui.back.pop() else {
            return false;
        };
        self.open_page(page);
        true
    }

    /// Shows `page` without remembering the one left (`navigate` and Back do that).
    fn open_page(&mut self, page: Page) {
        let before = self.ui.page;
        match page {
            Page::Discover => self.open_mods(),
            // The profile's resource packs are Home's Packs tab; the shelf of the data packs
            // opens from Discover's "Installed" link for that kind.
            Page::Packs => {
                self.select_home_tab(crate::home::tabs::Collection::Resource);
                self.ui.page = Page::Home;
            }
            Page::Skins => {
                self.skins_open();
                self.ui.page = page;
            }
            // A hosted server's page needs a server: with none open, its list is Home's tab.
            Page::Hosting if !self.hosted_open() => self.show_saved_servers(),
            _ => self.ui.page = page,
        }
        self.finish_page_change(before);
    }

    pub(crate) fn finish_page_change(&mut self, before: Page) {
        if self.ui.page != before {
            // "Your data" stays open while the player is on Settings, and closes once they leave.
            if before == Page::Settings {
                self.collection.view = None;
            }
            if before == Page::Hosting {
                self.servers.reset_public_lookup();
            }
            self.close_server_layers();
            self.storage_builds.confirm = None;
            self.storage_confirm = None;
            if self.ui.page == Page::Settings
                && self.ui.settings.section == settings::Section::Storage
            {
                self.refresh_storage(None, false);
            }
            self.refresh_open_storage_builds();
        }
    }

    pub(super) fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        crate::clock::set_preference(
            self.settings.reduce_motion,
            self.settings.reduced_graphics(),
        );
        cx.set_reduce_motion(crate::motion::still());
        crate::motion::note_power(cx);
        crate::motion::note_benchmark(self.bench.is_some());
        crate::widgets::dropdown::new_frame(&self.theme);
        let size = window.viewport_size();
        self.window_width = f32::from(size.width);
        self.window_height = f32::from(size.height);
        self.scale = window.scale_factor();
        self.scale_factor = self.scale;
        self.window_long_side = self.window_width.max(self.window_height);
        let page = self.ui.page;
        // Tint the frame from the very same decoded picture that will be drawn behind the page.
        // The picture is behind every page, not Home's alone, so leaving Home keeps it.
        let photo = self.home_photo(window, cx);
        let wallpaper = self.wallpaper();
        crate::paint::begin(&self.theme);
        let wallpaper_layer = wallpaper.then(|| {
            let page: gpui::Hsla = rgb(palette().background).into();
            self.ui
                .backdrop
                .render(&self.settings, &self.theme, photo.clone(), window)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(page.opacity(self.settings.background_dim())),
                )
        });
        scrolls_begin();
        // Records start-up and UI frame times, and lets a benchmark window begin once the
        // window has drawn. Nothing on screen is read here: a benchmark reads where the build
        // list was left, and moves it, between frames (`bench_wheel`).
        let now = std::time::Instant::now();
        self.ui.rail_drawn = Some(self.rail_open_at(now));
        #[cfg(test)]
        if let Some(open) = self.ui.rail_pin {
            self.ui.rail_drawn = Some(open);
        }
        let gap = self.perf.frame(now);
        if let Some(bench) = &mut self.bench {
            bench.frame(now, gap);
        }
        // The scenery (or the player's picture) stands in the profile banner, not behind the
        // window: the window is the flat chrome and the page one solid panel.
        self.ui.home.art =
            (page == Page::Home && self.settings.scenery() && !wallpaper).then(|| {
                // Sunrise's day draws its painted banner (mountains and pines that fade into the
                // light panel themselves); a picture or another theme stands its scene.
                let sunrise = photo.is_none()
                    && matches!(
                        sunrise_launcher::themes::resolve(self.settings.theme.as_deref()),
                        sunrise_launcher::themes::Resolved::Builtin(t) if t.is_sunrise()
                    );
                if sunrise && !self.theme.dark {
                    crate::home::Art::Fading(
                        div().absolute().inset_0().child(
                            gpui::img("banner-light.svg")
                                .size_full()
                                .object_fit(gpui::ObjectFit::Cover),
                        ),
                    )
                } else {
                    // A built-in theme with a banner design (Sunrise's night among them, whichever
                    // of its two themes is picked) draws it in place of its scene (a sky shows only
                    // stars in a banner's height); a picture or any other theme stands its scene.
                    let design = photo.is_none().then(|| {
                        match sunrise_launcher::themes::resolve(self.settings.theme.as_deref()) {
                            sunrise_launcher::themes::Resolved::Builtin(t) if t.is_sunrise() => {
                                crate::home::banner_art(sunrise_launcher::themes::DAWN_THEME.id)
                            }
                            sunrise_launcher::themes::Resolved::Builtin(t) => {
                                crate::home::banner_art(t.id)
                            }
                            _ => None,
                        }
                    });
                    match design.flatten() {
                        Some(art) => crate::home::Art::Fading(art),
                        None => crate::home::Art::Scene(self.ui.backdrop.render(
                            &self.settings,
                            &self.theme,
                            photo.clone(),
                            window,
                        )),
                    }
                }
            });
        crate::selectable::begin();
        crate::tokens::set_roundness(self.corner_roundness());
        // The plates drawn with `glass::backdrop` (the title bar, dialogs' backdrops) take the
        // theme's own plate colour, not the Outline look's default.
        crate::glass::set_panel(self.theme.look.plate);
        self.modal_before(window, cx);
        self.servers.note_focus(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        // Tooltips made from here to the layers belong to the page (`tooltip::tip`).
        crate::widgets::tooltip::tips_page(self.layer_open());
        let rail = self.sidebar(cx);
        if self.ui.rail.is_some_and(|fade| fade.moving(now)) {
            window.request_animation_frame();
        }
        let title_bar = self.title_bar(window, cx);
        let content = match page {
            Page::Settings => self.settings(window, cx),
            Page::Skins => self.skins_page(window, cx).into_any_element(),
            Page::Home => self.home(window, cx),
            Page::Hosting => {
                let body = self.hosting(cx);
                // Back to Home's Servers tab, where the server's card is.
                let back = div()
                    .id("host-back-home")
                    .reach()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(tokens::LABEL))
                    .text_color(rgb(palette().muted))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(palette().text)))
                    .child(crate::widgets::icons::line(
                        "arrow-left-01",
                        16.,
                        crate::widgets::focus::c(palette().muted),
                    ))
                    .child(tr("Servers"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.leave_hosted();
                        cx.notify();
                    }));
                let head = div()
                    .px(px(24.))
                    .pt(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().flex().child(back))
                    .child(crate::widgets::nav::page_head(self.hosted_title(), None));
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .text_color(rgb(palette().text))
                    .child(head)
                    .child(body)
                    .into_any_element()
            }
            _ => self.mods(window, cx),
        };
        let content = if let Some(at) = self.ui.page_transition(page, now, crate::motion::still()) {
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let start = *START.get_or_init(Instant::now);
            let id = at.saturating_duration_since(start).as_micros() as usize;
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .child(content)
                .with_animation(
                    ElementId::named_usize("page-turn", id),
                    crate::motion::eased(crate::motion::PAGE),
                    |d, p| d.opacity(p).top(px(tokens::RISE * (1. - p))),
                )
                .into_any_element()
        } else {
            content
        };
        let status = self.status_strip(cx);
        let status = if let Some(strip) = status {
            let since = *self.ui.status_strip_since.get_or_insert_with(Instant::now);
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let start = *START.get_or_init(Instant::now);
            let id = since.saturating_duration_since(start).as_micros() as usize;
            let toast_layer = self.toast_layer.clone();
            let measure = gpui::canvas(
                move |bounds, _, cx| {
                    let h = f32::from(bounds.size.height);
                    if h > 0. {
                        let toast_layer = toast_layer.clone();
                        cx.defer(move |cx| {
                            crate::toast::set_top_extra(h + 8., toast_layer.as_ref(), cx);
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0();
            Some(
                div()
                    .id("status-strip-wrapper")
                    .relative()
                    .flex_none()
                    .overflow_hidden()
                    .with_animation(
                        ElementId::named_usize("status-strip-enter", id),
                        crate::motion::eased(sunrise_launcher_theme::QUICK),
                        |d, p| {
                            if p < 1. {
                                d.max_h(px(64. * p)).opacity(p)
                            } else {
                                d.opacity(1.)
                            }
                        },
                    )
                    .child(strip)
                    .child(measure),
            )
        } else {
            crate::toast::set_top_extra(0., self.toast_layer.as_ref(), cx);
            if self.ui.status_strip_since.take().is_some() {
                self.ui.status_strip_gone = Some(Instant::now());
            }
            let quick = sunrise_launcher_theme::QUICK;
            self.ui
                .status_strip_gone
                .filter(|gone| gone.elapsed() < quick.duration())
                .map(|gone| {
                    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
                    let start = *START.get_or_init(Instant::now);
                    let id = gone.saturating_duration_since(start).as_micros() as usize;
                    div().id("status-strip-closing").flex_none().with_animation(
                        ElementId::named_usize("status-strip-exit", id),
                        crate::motion::eased(quick),
                        |d, p| d.h(px((tokens::ACTION + 2.) * (1. - p))),
                    )
                })
        };
        let pane_page: gpui::Hsla = rgb(palette().background).into();
        let pane = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(crate::tokens::r(crate::tokens::R_PANEL))
            .bg(if wallpaper {
                pane_page.opacity(WINDOW_PANE)
            } else {
                pane_page
            })
            .border_1()
            .border_color(rgb(palette().divider))
            .overflow_hidden()
            .children(status)
            .children(self.registry_notice_strip(cx))
            .child(content);
        let mut frame = div()
            .id("launcher-frame")
            .track_focus(&self.root_focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .text_color(rgb(palette().text))
            .font_family(sunrise_launcher_theme::glass::FONT)
            .text_size(px(tokens::BODY))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // An open menu that filters as it is typed in takes the keys first.
                if crate::widgets::dropdown::type_key(ev, window, cx) {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let k = &ev.keystroke;
                // Alt+Left goes back, unless a layer (a dialog, a sheet, the search) has the keys.
                if k.modifiers.alt && k.key == "left" && !this.layer_open() && this.go_back() {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let command = if cfg!(target_os = "macos") {
                    k.modifiers.platform
                } else {
                    k.modifiers.control
                };
                if !command || k.modifiers.shift || k.modifiers.alt {
                    return;
                }
                match k.key.as_str() {
                    "k" if this.toggle_search() => {}
                    "b" if !this.layer_open() => this.toggle_sidebar(),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "tab" => {
                        if ev.keystroke.modifiers.shift {
                            window.focus_prev(cx)
                        } else {
                            window.focus_next(cx)
                        }
                    }
                    "escape" if this.viewer_close(cx) => {}
                    "left" if this.viewer_step(-1, cx) => {}
                    "right" if this.viewer_step(1, cx) => {}
                    "escape" if this.sign_in_screen.open && this.close_sign_in_menu() => {}
                    "escape" if this.sign_in_screen.open => {
                        this.cancel_sign_in();
                        this.sign_in_screen.open = false;
                    }
                    "escape" if this.sheet_escape() => {}
                    "escape" if this.instances.dialog.is_some() => {
                        this.instance_escape();
                    }
                    "escape" if this.ui.page == Page::Hosting && this.hosting_escape() => {}
                    "escape" if this.servers_escape() => {}
                    // Ticked mods or packs: Escape clears them, Ctrl/Cmd+A ticks every row shown.
                    "escape" | "a" if this.selection_key(ev, window) => {}
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(title_bar)
            .children(self.settings_save_notice(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    // The sidebar runs flush to the window's edge; the page panel keeps a margin
                    // on its other sides (Figma: 12).
                    .pr(px(12.))
                    .pb(px(12.))
                    .child(rail)
                    .child(pane),
            );
        // What lies over the page, bottom to top. The top one has the keyboard (`modal`).
        crate::widgets::tooltip::tips_layers();
        self.versions_focus(window);
        let create = (page == Page::Home && self.home_on_servers())
            .then(|| self.hosting_create(cx))
            .flatten();
        let sheet = self.live_sheet(window, cx);
        let sign_in = self.sign_in_screen.open.then(|| self.owner_screen(cx));
        let profile = self.profile_dialog(cx);
        let mut layers: Vec<_> = [create, profile, sheet, sign_in]
            .into_iter()
            .flatten()
            .collect();
        let top = self.modal(layers.pop(), window, cx);
        frame = frame.children(layers).children(top);
        frame = frame.children(self.viewer(window, cx));
        self.pictures.free_retired(window);
        div()
            .relative()
            .size_full()
            .when(!wallpaper, |root| root.bg(rgb(palette().chrome)))
            .children(wallpaper_layer)
            .child(frame)
            .children(titlebar::resize_handles(window))
    }
}

#[cfg(test)]
mod tests {
    use super::Page;

    #[test]
    fn pack_views_keep_the_packs_tab_selected() {
        for page in [Page::Packs, Page::PackFind, Page::PackProject] {
            assert!(page.active_tab() == Page::Packs);
        }
        for page in [Page::Discover, Page::Project] {
            assert!(page.active_tab() == Page::Discover);
        }
    }

    #[test]
    fn page_switch_transitions_only_when_destination_changes_and_rests_after_duration() {
        let mut state = super::State::default();
        let t0 = std::time::Instant::now();
        assert!(state.page_transition(Page::Home, t0, false).is_none());
        assert_eq!(state.page_switched.unwrap().0, Page::Home);
        let t1 = t0 + std::time::Duration::from_millis(50);
        assert_eq!(state.page_transition(Page::Settings, t1, false), Some(t1));
        assert_eq!(
            state.page_transition(
                Page::Settings,
                t1 + std::time::Duration::from_millis(100),
                false
            ),
            Some(t1)
        );
        assert!(state
            .page_transition(
                Page::Settings,
                t1 + std::time::Duration::from_millis(300),
                false
            )
            .is_none());
        // Reduced motion snaps without starting a transition.
        let t2 = t1 + std::time::Duration::from_millis(400);
        assert!(state.page_transition(Page::Home, t2, true).is_none());
        // Sub-tabs within the same top-level section do not replay the whole-page entrance.
        let t3 = t2 + std::time::Duration::from_millis(50);
        assert_eq!(state.page_transition(Page::Project, t3, false), Some(t3));
        let t4 = t3 + std::time::Duration::from_millis(300);
        assert!(state.page_transition(Page::Discover, t4, false).is_none());
    }

    #[test]
    fn leaving_storage_cancels_counts_and_clears_confirmations() {
        {
            let mut settings = crate::settings::SettingsView::default();
            let mut builds = crate::storage_builds::View::default();
            let count = crate::storage_report::Work::count_for_test();
            let count_token = count.cancel_token();
            settings.storage_work = Some(count);
            let (generation, builds_cancel) = builds.start_count(false).unwrap();
            builds.confirm = Some(crate::storage_builds::Confirm::One("26.3-0.1.0".into()));
            let mut storage_confirm = Some(Some(sunrise_launcher::storage::Category::OtherCaches));

            crate::storage_report::stop_storage_counts(
                &mut settings,
                &mut builds,
                &mut storage_confirm,
            );
            assert!(count_token.is_cancelled());
            assert!(!settings.storage_busy());
            assert!(builds_cancel.is_cancelled());
            assert!(builds.confirm.is_none());
            assert!(storage_confirm.is_none());
            builds.accept_rows(generation, Vec::new());
            assert!(!builds.has_rows());
        }
        // A Clear in flight survives leaving Storage while build counting still stops.
        let mut settings = crate::settings::SettingsView::default();
        let mut builds = crate::storage_builds::View::default();
        let clearing = crate::storage_report::Work::clear_for_test();
        let clear_token = clearing.cancel_token();
        settings.storage_work = Some(clearing);
        let (_, builds_cancel) = builds.start_count(false).unwrap();
        let mut storage_confirm = Some(None);
        crate::storage_report::stop_storage_counts(
            &mut settings,
            &mut builds,
            &mut storage_confirm,
        );
        assert!(!clear_token.is_cancelled());
        assert!(settings.storage_busy());
        assert!(builds_cancel.is_cancelled());
        assert!(storage_confirm.is_none());
    }
}
