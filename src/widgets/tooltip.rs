//! Tooltips for controls shown by their icon alone, and the page/layer tracking that keeps one
//! from showing over the menu or dialog its control opened.
use gpui::{div, prelude::*, px, rgb, App, SharedString, Window};

use crate::look::rad;
use crate::paint::palette;
use sunrise_launcher_theme::glass::{radius, FONT};

/// A tooltip's view: one line on a solid float.
/// A tooltip's label, and whether it sits above and right of the pointer rather than below.
pub struct Tip(SharedString, bool);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        // Offset below the pointer so tooltips never sit directly on top of the hovered button,
        // or above and right of it where what grows under the button must stay in view.
        // Found by its text in window tests: `tooltip: <text>`.
        let text = self.0.clone();
        let place = if self.1 {
            div().mt(px(-38.)).pl(px(16.))
        } else {
            div().pt(px(20.)).pl(px(4.))
        };
        place
            .debug_selector(move || format!("tooltip: {text}"))
            .child(
                div()
                    .max_w(px(360.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(rad(radius::CONTROL)))
                    .bg(rgb(palette().raised))
                    .border_1()
                    .border_color(rgb(palette().line))
                    .font_family(FONT)
                    .text_size(px(13.))
                    .text_color(rgb(palette().text))
                    .child(self.0.clone()),
            )
    }
}

thread_local! {
    /// Whether a menu, sheet or dialog lies over the page in the frame drawn last.
    static PAGE_COVERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the frame is drawing the page (rail, header, page) rather than what lies over it.
    static DRAWING_PAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Before the page is drawn: whether a layer will lie over it (`Launcher::layer_open`).
pub fn tips_page(covered: bool) {
    PAGE_COVERED.set(covered);
    DRAWING_PAGE.set(true);
}

/// Before the layers over the page are drawn: their own tooltips always show.
pub fn tips_layers() {
    DRAWING_PAGE.set(false);
}

/// Whether a tooltip made while drawing the page (`on_page`) may show now. GPUI shows one half
/// a second after the pointer stops, and a click doesn't cancel that: the button that opened a
/// menu or dialog put its tooltip on top of it. A page under a layer shows none.
fn tip_shows(on_page: bool) -> bool {
    !(on_page && PAGE_COVERED.get())
}

/// What a tooltip that may not show draws: nothing.
struct NoTip;

impl Render for NoTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// `.tooltip(tooltip::tip(label))`: the label of an icon-only control, on hover.
pub fn tip(label: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let label: SharedString = label.into();
    tip_with(move |_| label.clone())
}

thread_local! {
    /// Counts menus opened and closed: a tooltip built before one changed is stale.
    static MENUS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A menu opened or closed (every one goes through `close_menus` first).
pub fn menus_changed() {
    MENUS.set(MENUS.get().wrapping_add(1));
}

/// [`tip`] that shows nothing while the menu its control opens is open: `open` as the control
/// was drawn, and checked again when the tip would show, so a tip already on its way when the
/// menu opened never shows over it.
pub fn tip_unless(
    open: bool,
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let shown = tip(label);
    let drawn = MENUS.get();
    move |window, cx| {
        if open || MENUS.get() != drawn {
            cx.new(|_| NoTip).into()
        } else {
            shown(window, cx)
        }
    }
}

/// A tooltip whose label is read when it shows, not when the pointer arrived: a click in
/// between can change what the control does.
pub fn tip_with(
    label: impl Fn(&App) -> SharedString + 'static,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    tip_placed(label, false)
}

/// [`tip`], shown above and right of the pointer: for a control that grows something under
/// itself on hover, such as a folded profile's actions.
pub fn tip_above(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let label: SharedString = label.into();
    tip_placed(move |_| label.clone(), true)
}

fn tip_placed(
    label: impl Fn(&App) -> SharedString + 'static,
    above: bool,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let on_page = DRAWING_PAGE.get();
    move |_, cx| {
        if tip_shows(on_page) {
            let label = label(cx);
            cx.new(|_| Tip(label, above)).into()
        } else {
            cx.new(|_| NoTip).into()
        }
    }
}

#[cfg(test)]
mod tests;
