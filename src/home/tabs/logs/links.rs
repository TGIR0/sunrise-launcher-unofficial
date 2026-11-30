//! The "Shared N" chip in the Logs row and the popover it opens: every link still up, newest
//! first, each with Copy link, Open and Delete, and Retry under one whose delete failed.
use super::menus::menu_handles;
use super::share::SharedRow;
use super::*;
use crate::widgets::button::icon_only;
use crate::widgets::dropdown::{self, Close};
use crate::widgets::focus::c;
use gpui::{AnimationExt as _, AnyElement};
use std::cell::Cell;

/// How wide the popover is, when the window has the room.
const WIDTH: f32 = 340.;

thread_local! {
    /// Where the chip's bottom edge was last drawn in the window: how much room the popover has
    /// under it before it scrolls.
    static CHIP_BOTTOM: Cell<Option<f32>> = const { Cell::new(None) };
}

impl Launcher {
    /// The chip, and under it the popover while it is open; none while nothing is shared.
    pub(super) fn shared_chip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let logs = &self.ui.home.tabs.logs;
        if logs.shared.is_empty() {
            return None;
        }
        let open = logs.menu == Some(Menu::Shared);
        let (toggle, close) = menu_handles(cx, Menu::Shared);
        let press = toggle.clone();
        let style = match open {
            true => Style::Accent,
            false => Style::Secondary,
        };
        let count = logs.shared.len().to_string();
        let chip = button(
            "home-logs-shared",
            trf("Shared {count}", &[("count", &count)]),
            Look::new(style, Size::Medium).icon("link-01"),
        )
        .on_click(move |_, window, cx| press(window, cx));
        let chip = dropdown::with_keys(chip, open, toggle, close.clone());
        let wrap = div()
            .relative()
            .flex_none()
            .child(chip)
            .child(chip_marker());
        if !open {
            return Some(wrap);
        }
        let rows = logs
            .shared
            .iter()
            .rev()
            .enumerate()
            .map(|(n, row)| self.shared_row(n, row, cx))
            .collect();
        Some(wrap.children(self.shared_layer(rows, close)))
    }

    /// The open popover over everything after it, with a backdrop whose press closes it: a raised
    /// plate under the chip, its right edge on the chip's, scrolling when the window is short.
    fn shared_layer(&self, rows: Vec<AnyElement>, close: Close) -> [gpui::Deferred; 2] {
        let p = palette();
        let backdrop = {
            let close = close.clone();
            div()
                .absolute()
                .top(px(-4000.))
                .left(px(-4000.))
                .w(px(8000.))
                .h(px(8000.))
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    close(window, cx)
                })
        };
        let width = WIDTH.min(self.window_width - 24.).max(200.);
        let below = tokens::CONTROL + dropdown::GAP;
        let room = CHIP_BOTTOM
            .get()
            .map_or(400., |bottom| {
                self.window_height - bottom - dropdown::GAP - 12.
            })
            .max(120.);
        let plate = div()
            .id("home-logs-shared-menu")
            .absolute()
            .right_0()
            .top(px(below))
            .w(px(width))
            .max_h(px(room))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(tokens::r(tokens::R_CONTROL))
            .border_1()
            .border_color(c(p.divider))
            .bg(c(p.raised))
            .shadow(crate::sheets::plate_shadow())
            .text_color(c(p.text))
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_: &gpui::ScrollEvent, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("home-logs-shared-rows")
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows.into_iter().map(|row| div().flex_none().child(row))),
            );
        let plate = dropdown::with_keys(plate, true, close.clone(), close);
        // It fades in from 4 px higher up, as the other menus do, except while a benchmark runs
        // and under reduced motion.
        let plate = match crate::motion::arrivals() {
            true => plate
                .with_animation(
                    "home-logs-shared-menu-in",
                    crate::motion::eased(sunrise_launcher_theme::QUICK),
                    move |d, t| d.opacity(t).top(px(below - dropdown::GAP * (1. - t))),
                )
                .into_any_element(),
            false => plate.into_any_element(),
        };
        [
            gpui::deferred(backdrop).with_priority(9),
            gpui::deferred(plate).with_priority(10),
        ]
    }

    /// One shared log: its address over the profile and day, its three actions on the right, and
    /// under it, after a failed delete, a line to try again with the reason as its tooltip.
    fn shared_row(&self, n: usize, row: &SharedRow, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let id = |name: &'static str| ElementId::from((SharedString::from(name), n));
        let (copy, open) = (row.entry.url.clone(), row.entry.url.clone());
        let small = |icon: &'static str| Look::new(Style::Ghost, Size::Small).icon(icon);
        let copy = icon_only(id("home-logs-link-copy"), small("copy-01"))
            .tooltip(crate::widgets::tooltip::tip(tr("Copy link")))
            .on_click(move |_, _, cx| {
                crate::selectable::clipboard::copy_to_clipboard(
                    cx,
                    gpui::ClipboardItem::new_string(copy.clone()),
                )
            });
        let open = icon_only(id("home-logs-link-open"), small("arrow-up-right-01"))
            .tooltip(crate::widgets::tooltip::tip(tr("Open link")))
            .on_click(move |_, _, cx| cx.open_url(&open));
        let remove = match row.busy {
            true => icon_only(id("home-logs-unshare"), small("delete-02").disabled(true))
                .tooltip(crate::widgets::tooltip::tip(tr("Deleting…"))),
            false => {
                let gone = row.entry.id.clone();
                icon_only(id("home-logs-unshare"), small("delete-02"))
                    .tooltip(crate::widgets::tooltip::tip(tr("Delete")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unshare_log(&gone, cx);
                        cx.notify();
                    }))
            }
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(tokens::BODY))
                            .child(crate::selectable::selectable(row.entry.url.clone())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(tokens::SMALL))
                            .text_color(c(p.muted))
                            .child(row.details()),
                    ),
            )
            .child(copy)
            .child(open)
            .child(remove);
        let failed = row
            .error
            .as_ref()
            .filter(|_| !row.busy)
            .map(|error| self.delete_failed(n, &row.entry.id, error, cx));
        div()
            .id(id("home-logs-shared-row"))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(6.))
            .rounded(tokens::r(tokens::R_SMALL))
            .hover(|s| s.bg(c(p.hover)))
            .child(line)
            .children(failed)
            .into_any_element()
    }

    /// "Delete failed · Retry" in the danger colour, the whole reason in its tooltip.
    fn delete_failed(
        &self,
        n: usize,
        id: &str,
        error: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let gone = id.to_string();
        let retry = crate::widgets::button::link(
            ElementId::from((SharedString::from("home-logs-unshare-retry"), n)),
            tr("Retry"),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.unshare_log(&gone, cx);
            cx.notify();
        }));
        div()
            .id(ElementId::from((
                SharedString::from("home-logs-unshare-failed"),
                n,
            )))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(tokens::SMALL))
            .text_color(c(palette().danger))
            .tooltip(crate::widgets::tooltip::tip(error.to_string()))
            .child(tr("Delete failed"))
            .child("·")
            .child(retry)
    }
}

/// Takes no room: notes where the chip's bottom edge is, for the popover's height.
fn chip_marker() -> impl IntoElement {
    gpui::canvas(
        |bounds, _, _| CHIP_BOTTOM.set(Some(f32::from(bounds.bottom()))),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
