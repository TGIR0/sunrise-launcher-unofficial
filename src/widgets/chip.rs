//! Chips: filter chips, source chips (Sunrise, Modrinth, GitHub) and tags.
use super::focus::c;
use super::*;
use crate::paint::palette;

/// Modrinth's brand green (#1BD96A). A brand colour, so the one hex value a chip is drawn with.
pub(crate) const MODRINTH: u32 = 0x1bd96a;

/// A chip's height, padding and gap between its parts, as the Figma file draws them.
const HEIGHT: f32 = 24.;
const PADDING: f32 = 10.;
const GAP: f32 = 4.;

/// What a chip says: a plain filter, the one that is on, or the source it comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// An outline chip, off.
    Neutral,
    /// A filled chip, on.
    Selected,
    /// Sunrise's own mods and servers: the peach.
    Sunrise,
    /// From Modrinth.
    Modrinth,
}

/// The colours a chip of one kind is drawn in.
struct Look {
    /// The fill, or none for an outline.
    fill: Option<Hsla>,
    stroke: Hsla,
    label: Hsla,
}

fn look(kind: Kind) -> Look {
    let p = palette();
    match kind {
        Kind::Neutral => Look {
            fill: None,
            stroke: c(p.line),
            label: c(p.muted),
        },
        // A step stronger than the outline: the selected fill, with a muted edge.
        Kind::Selected => Look {
            fill: Some(c(p.selected)),
            stroke: c(p.muted).opacity(0.4),
            label: c(p.text),
        },
        Kind::Sunrise => Look {
            fill: Some(c(p.accent_ink)),
            stroke: c(p.accent_ink),
            label: c(p.chrome),
        },
        Kind::Modrinth => Look {
            fill: Some(c(MODRINTH)),
            stroke: c(MODRINTH),
            label: c(p.chrome),
        },
    }
}

/// The box every chip is: its height, padding, 1 px stroke, corners and label size, in the
/// colours of `kind`. The callers add the label and any icon.
fn shape(kind: Kind) -> Div {
    let look = look(kind);
    let base = div()
        .flex_none()
        .h(px(HEIGHT))
        .px(px(PADDING))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(GAP))
        .rounded(crate::tokens::r(crate::tokens::R_CONTROL))
        .border_1()
        .border_color(look.stroke)
        .text_size(px(crate::tokens::SMALL))
        .text_color(look.label);
    match look.fill {
        Some(fill) => base.bg(fill),
        None => base,
    }
}

/// A chip that is not clicked: a label in a chip's box, for saying what a thing is.
pub(crate) fn tag(label: impl Into<SharedString>, kind: Kind) -> Div {
    shape(kind).child(label.into())
}
