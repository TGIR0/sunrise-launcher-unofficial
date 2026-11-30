//! "Open microsoft.com/link", the sign-in sheet's main action: a Primary split button. Its main
//! part opens the code page in the default browser; its chevron opens a menu of the other ways
//! there, a private window (where the browser has one) and Copy link, in the menu card the
//! launcher's other menus use, gliding in under the button.
use super::*;
use crate::widgets::focus::{c, focus_ring, mix};
use crate::widgets::menu::{self, Row};
use crate::widgets::{hover_fade, pin_hover, press, track_hover};
use gpui::{AnimationExt as _, MouseButton, MouseDownEvent};
use std::cell::Cell;

/// The split button's height: a little taller than a Medium button, as the sheet's one action.
const HEIGHT: f32 = 40.;
/// The chevron part's width.
const CARET: f32 = 42.;
/// The menu's width, and the gap between the button and it.
const WIDTH: f32 = 236.;
const GAP: f32 = 4.;
/// The chevron's id, which its hover is also kept under while the menu is open.
const CARET_ID: &str = "owner-open-more";

thread_local! {
    /// Whether the chevron's menu is open.
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

/// Closes the menu, and says whether it was open: Escape closes it before the sheet.
pub(super) fn close_menu() -> bool {
    let was = OPEN.replace(false);
    if was {
        crate::widgets::tooltip::menus_changed();
    }
    was
}

fn toggle_menu() {
    OPEN.set(!OPEN.get());
    crate::widgets::tooltip::menus_changed();
}

/// Which part of the split button a half is: the corners it rounds and the edge it leaves off.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Main,
    Caret,
}

/// The split button for the page at `uri`, full width, with its menu while that is open.
pub(super) fn split(uri: &str, has_private: bool, cx: &mut Context<Launcher>) -> Div {
    let open = OPEN.get();
    let ink = c(palette().accent_on);
    let main_uri = uri.to_string();
    let main = half("owner-open", Side::Main)
        .flex_1()
        .min_w_0()
        .gap(px(8.))
        .px(px(14.))
        .child(crate::widgets::icons::line(
            if has_private {
                "view-off-slash"
            } else {
                "arrow-up-right-01"
            },
            16.,
            ink,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(trf("Open {link}", &[("link", short_link(uri))])),
        )
        // A private window by default where there is one: the browser's own Microsoft sign-in
        // (another account, a work one) then can't take the code instead of the one asked for.
        .on_click(move |_, _, cx| {
            if has_private {
                microsoft::open_private(&main_uri, cx);
            } else {
                cx.open_url(&main_uri);
            }
        });
    pin_hover(&SharedString::from(CARET_ID), open);
    let caret = half(CARET_ID, Side::Caret)
        .w(px(CARET))
        .child(crate::widgets::motion_bits::chevron(
            CARET_ID, open, 16., ink,
        ))
        .tooltip(crate::widgets::tooltip::tip_unless(
            open,
            tr("More ways to open"),
        ))
        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
            toggle_menu();
            cx.notify();
        }));
    // The seam: a dark hairline between the two parts, as one button cut in two.
    let seam = div()
        .flex_none()
        .w(px(1.))
        .h_full()
        .bg(gpui::hsla(0., 0., 0., 0.22));
    let group = div()
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex()
        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        // As an enabled Primary stands off the page (`widgets::button`).
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., 0.35),
            offset: gpui::point(px(0.), px(2.)),
            blur_radius: px(8.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(main)
        .child(seam)
        .child(caret);
    if !open {
        return group;
    }
    group.children(menu_layer(uri, has_private, cx))
}

/// One part of the split button: a Primary face rounded on its outer side only, with the
/// hover, press and keyboard ring every button has. The caller adds what it shows and does.
fn half(id: &'static str, side: Side) -> Stateful<Div> {
    let p = palette();
    let key = SharedString::from(id);
    let radius = crate::tokens::r(crate::tokens::R_CONTROL);
    let round = move |d: Div| match side {
        Side::Main => d.rounded_l(radius),
        Side::Caret => d.rounded_r(radius),
    };
    let hover = mix(c(p.accent), c(p.hover), 0.25);
    let layer = hover_fade(
        &key,
        move || round(div().absolute().inset_0()),
        move |d, a| {
            d.bg(Hsla {
                a: hover.a * a,
                ..hover
            })
        },
    );
    let el = div()
        .id(id)
        .relative()
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h_full()
        .border_t_1()
        .border_b_1()
        .when(side == Side::Main, |d| d.border_l_1().rounded_l(radius))
        .when(side == Side::Caret, |d| d.border_r_1().rounded_r(radius))
        .border_color(mix(c(p.accent), c(p.accent_on), 0.3))
        .bg(c(p.accent))
        .text_color(c(p.accent_on))
        .text_size(px(crate::tokens::BODY))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .focus_visible(|s| s.shadow(focus_ring(palette().focus)))
        .seen();
    let el = track_hover(el, key.clone()).child(layer);
    press(el, &key, |d| d.top(px(1.)))
}

/// The open menu, hung under the button at its right edge, and the layer under it that closes
/// it on a press anywhere else. Both are drawn after the sheet, so nothing in it covers them.
fn menu_layer(uri: &str, has_private: bool, cx: &mut Context<Launcher>) -> [gpui::Deferred; 2] {
    let p = palette();
    let backdrop = div()
        .absolute()
        .top(px(-4000.))
        .left(px(-4000.))
        .w(px(8000.))
        .h(px(8000.))
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _: &MouseDownEvent, _, cx| {
                close_menu();
                cx.notify();
            }),
        );
    let card = div()
        .id("owner-open-menu")
        .absolute()
        .right_0()
        .w(px(WIDTH))
        .p(px(8.))
        .rounded(crate::tokens::r(crate::tokens::R_CARD))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.raised))
        .text_color(rgb(p.text))
        .shadow_lg()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(menu_rows(uri, has_private, cx))
        // It fades in from a little nearer the button, as the dropdowns' menus do.
        .with_animation(
            "owner-open-menu-in",
            crate::motion::eased(sunrise_launcher_theme::QUICK),
            |d, t| d.opacity(t).top(px(HEIGHT + GAP * t)),
        );
    [
        gpui::deferred(backdrop).with_priority(9),
        gpui::deferred(card).with_priority(10),
    ]
}

/// Open in normal window (only where the main button opens a private one) and Copy link. Each
/// closes the menu.
fn menu_rows(uri: &str, has_private: bool, cx: &mut Context<Launcher>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if has_private {
        // The main button opens a private window; the menu keeps the ordinary one.
        let uri = uri.to_string();
        rows.push(menu::row(
            Row::new(
                "owner-open-normal",
                "arrow-up-right-01",
                tr("Open in normal window"),
            ),
            cx.listener(move |_, _: &ClickEvent, _, cx| {
                close_menu();
                cx.open_url(&uri);
                cx.notify();
            }),
        ));
    }
    let link = uri.to_string();
    rows.push(menu::row(
        Row::new("owner-copy-link", "link-01", tr("Copy link")),
        cx.listener(move |_, _: &ClickEvent, _, cx| {
            close_menu();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
            crate::toast::say(trf("Copied {address}", &[("address", short_link(&link))]));
            cx.notify();
        }),
    ));
    rows
}
