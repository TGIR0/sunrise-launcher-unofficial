//! What the sign-in is doing, under the code: a line with a small turning ring while it waits on
//! Microsoft, and the notice that says what went wrong when it failed.
use super::*;
use crate::widgets::focus::c;
use gpui::AnimationExt as _;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The ring's size and the width of its stroke.
const RING: f32 = 14.;
const STROKE: f32 = 2.;
/// One turn of the ring.
const TURN: std::time::Duration = std::time::Duration::from_millis(900);

/// `text` centred beside the turning ring.
pub(super) fn waiting(text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .py(px(2.))
        .text_size(px(crate::tokens::LABEL))
        .text_color(rgb(palette().muted))
        .child(spinner())
        .child(div().min_w_0().child(text.into()))
}

/// What went wrong, on a danger-tinted card with its mark.
pub(super) fn notice(text: &str) -> Div {
    let p = palette();
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(12.))
        .py(px(11.))
        .rounded(crate::tokens::r(crate::tokens::R_CARD))
        .border_1()
        .border_color(c(p.danger).opacity(0.32))
        .bg(c(p.danger).opacity(0.1))
        .text_size(px(crate::tokens::LABEL))
        .text_color(rgb(p.text))
        .child(div().pt(px(1.)).child(crate::widgets::icons::line(
            "alert-circle",
            16.,
            c(p.danger),
        )))
        .child(div().flex_1().min_w_0().child(text.to_string()))
}

/// The ring: a faint circle with a quarter of it in the accent, turning for as long as it is
/// shown (held back while the system saves power), and still under reduced motion.
fn spinner() -> AnyElement {
    let p = palette();
    let (ink, track) = (c(p.accent), c(p.text).opacity(0.16));
    let frame = div().flex_none().size(px(RING));
    if crate::motion::still() {
        return frame.child(ring(0.125, ink, track)).into_any_element();
    }
    frame
        .with_animation(
            "owner-sign-in-ring",
            crate::motion::endless(gpui::Animation::new(TURN).repeat()),
            move |d, t| d.child(ring(t, ink, track)),
        )
        .into_any_element()
}

/// The ring turned `turn` of the way round (0 to 1).
fn ring(turn: f32, ink: Hsla, track: Hsla) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let radius = (side - STROKE) / 2.;
            let middle = (
                f32::from(bounds.origin.x) + side / 2.,
                f32::from(bounds.origin.y) + side / 2.,
            );
            let at = |angle: f32| {
                gpui::point(
                    px(middle.0 + radius * angle.cos()),
                    px(middle.1 + radius * angle.sin()),
                )
            };
            let radii = gpui::point(px(radius), px(radius));
            let mut circle = gpui::PathBuilder::stroke(px(STROKE));
            circle.move_to(at(0.));
            circle.arc_to(radii, px(0.), false, true, at(PI));
            circle.arc_to(radii, px(0.), false, true, at(0.));
            if let Ok(path) = circle.build() {
                window.paint_path(path, track);
            }
            let from = turn * TAU - FRAC_PI_2;
            let mut arc = gpui::PathBuilder::stroke(px(STROKE));
            arc.move_to(at(from));
            arc.arc_to(radii, px(0.), false, true, at(from + FRAC_PI_2));
            if let Ok(path) = arc.build() {
                window.paint_path(path, ink);
            }
        },
    )
    .size(px(RING))
}
