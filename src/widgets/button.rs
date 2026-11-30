//! Buttons: Primary, Secondary, Ghost and Accent outline, in Medium and Small, with an optional
//! leading icon, and the square icon button. Every page draws its buttons from here.
use super::focus::{c, focus_ring, mix, Reach};
use super::*;
use crate::paint::palette;
use crate::tokens;

/// What a button says it does: the fill and edge it wears.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Style {
    /// The one main action of a view: a fill in the accent.
    Primary,
    /// An outlined control: a hairline edge, no fill.
    Secondary,
    /// Text only, until the pointer is over it.
    Ghost,
    /// The accent outline (the "Update" button): the accent as an edge, text in ink.
    Accent,
    /// A destructive action (delete, discard, replace): the danger colour as edge and text,
    /// so it never reads as the view's main way forward.
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Size {
    Medium,
    Small,
}

/// A button's look: its style and size, an optional leading icon, and whether it is disabled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub style: Style,
    pub size: Size,
    pub icon: Option<&'static str>,
    pub disabled: bool,
}

impl Look {
    pub(crate) const fn new(style: Style, size: Size) -> Self {
        Self {
            style,
            size,
            icon: None,
            disabled: false,
        }
    }

    /// The same look with `name` (a line icon, see [`crate::widgets::icons::line`]) before the label.
    pub(crate) const fn icon(self, name: &'static str) -> Self {
        Self {
            icon: Some(name),
            ..self
        }
    }

    pub(crate) const fn disabled(self, yes: bool) -> Self {
        Self {
            disabled: yes,
            ..self
        }
    }
}

/// Medium is the page's control height; Small sits beside dense rows.
impl Size {
    fn height(self) -> f32 {
        match self {
            Size::Medium => tokens::CONTROL,
            Size::Small => 28.,
        }
    }

    fn pad(self) -> f32 {
        match self {
            Size::Medium => 14.,
            Size::Small => 10.,
        }
    }

    fn gap(self) -> f32 {
        match self {
            Size::Medium => 8.,
            Size::Small => 6.,
        }
    }

    fn icon(self) -> f32 {
        match self {
            Size::Medium => 18.,
            Size::Small => 16.,
        }
    }

    fn text(self) -> f32 {
        match self {
            Size::Medium => tokens::BODY,
            Size::Small => tokens::LABEL,
        }
    }
}

/// The label and icon colour: white on the accent, the text colour everywhere else.
fn ink(style: Style) -> u32 {
    match style {
        Style::Primary => palette().accent_on,
        Style::Danger => palette().danger,
        Style::Secondary | Style::Ghost | Style::Accent => palette().text,
    }
}

/// The edge: a hairline in `line`, or in the accent ink for the accent outline.
fn edge(style: Style) -> Option<u32> {
    match style {
        Style::Secondary => Some(palette().line),
        Style::Accent => Some(palette().accent_ink),
        Style::Danger => Some(palette().danger),
        Style::Primary | Style::Ghost => None,
    }
}

/// The colour the hover fades in over the face. Primary lightens its accent a little toward
/// the hover tint, so it still reads as the accent.
fn hover_colour(style: Style) -> gpui::Hsla {
    match style {
        Style::Primary => mix(c(palette().accent), c(palette().hover), 0.25),
        Style::Danger => c(palette().danger).opacity(0.14),
        Style::Secondary | Style::Ghost | Style::Accent => c(palette().hover),
    }
}

/// A button with `label` (already translated by the caller) in `look`. The caller attaches the
/// click handler; a disabled button takes no hover, press or keyboard focus, so the caller
/// should not attach one either.
pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: Look,
) -> Stateful<Div> {
    make(id.into(), look, false, Some(label.into()))
}

/// The everyday button: [`Style::Secondary`] at [`Size::Medium`].
pub(crate) fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button(id, label, Look::new(Style::Secondary, Size::Medium))
}

/// A view's main action: [`Style::Primary`] at [`Size::Medium`].
pub(crate) fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button(id, label, Look::new(Style::Primary, Size::Medium))
}

/// A destructive action: [`Style::Danger`] at [`Size::Medium`].
pub(crate) fn danger(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button(id, label, Look::new(Style::Danger, Size::Medium))
}

/// A text link: small text in the accent ink, underlined, with the pointer cursor, brightening
/// toward the text colour under the pointer. For a quiet action inside a line of text or a
/// header (Select all), where a button's box would be too much. The caller attaches `on_click`.
pub(crate) fn link(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let p = palette();
    let bright = mix(c(p.accent_ink), c(p.text), 0.5);
    div()
        .id(id)
        .reach()
        .flex_none()
        .px(px(2.))
        .text_size(px(tokens::SMALL))
        .text_color(c(p.accent_ink))
        .underline()
        .cursor_pointer()
        .hover(move |s| s.text_color(bright))
        .child(label.into())
}

/// A square icon button (as tall as a Medium button) showing `icon` centred, with `tooltip`
/// (translated by the caller) on hover. Its look is a Medium `style` button with the icon alone.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    style: Style,
) -> Stateful<Div> {
    icon_button_opening(id, icon, tooltip, style, false)
}

/// An [`icon_button`] that can't be pressed now: faded, with `why` as its tooltip in place of
/// what it does. The caller leaves off the click while it is `Some`.
pub(crate) fn icon_button_unless(
    id: impl Into<ElementId>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    style: Style,
    why: Option<&'static str>,
) -> Stateful<Div> {
    match why {
        Some(why) => icon_only(id, Look::new(style, Size::Medium).icon(icon).disabled(true))
            .tooltip(crate::widgets::tooltip::tip(why)),
        None => icon_button(id, icon, tooltip, style),
    }
}

/// An [`icon_button`] that opens a menu, popover or dialog: while that is `open` its tooltip
/// stays away, so it never covers what the button opened.
pub(crate) fn icon_button_opening(
    id: impl Into<ElementId>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    style: Style,
    open: bool,
) -> Stateful<Div> {
    let tip: SharedString = tooltip.into();
    // No tooltip at all while it is open: one already up only goes once the element stops
    // asking for it, as GPUI keeps a shown tooltip until the pointer leaves.
    icon_only(id, Look::new(style, Size::Medium).icon(icon)).when(!open, |d| {
        d.tooltip(crate::widgets::tooltip::tip_unless(false, tip))
    })
}

/// A square button showing only `look`'s icon, with no tooltip: for a caller that names it in a
/// tooltip of its own (one read when it shows, or a reason it is disabled). GPUI takes one
/// tooltip per element, so an [`icon_button`] can't take a second.
pub(crate) fn icon_only(id: impl Into<ElementId>, look: Look) -> Stateful<Div> {
    make(id.into(), look, true, None)
}

/// The shared body of [`button`] and [`icon_button`]: the box, its fill and edge, its hover and
/// press, its icon and label, and the keyboard ring. `square` makes it as wide as it is tall, with
/// no side padding.
fn make(id: ElementId, look: Look, square: bool, text: Option<SharedString>) -> Stateful<Div> {
    // A label wider than the room a full-width button is given ends in an ellipsis rather than
    // running out of the button; a button the width of its own label never cuts it.
    let text = text.map(|text| div().min_w_0().truncate().child(text));
    // The hover and press state is keyed by the id's text, as the other shared controls key it.
    let key = SharedString::from(id.to_string());
    let (style, size) = (look.style, look.size);
    let text_ink = c(ink(style));
    let edge_colour = edge(style).map_or(gpui::transparent_black(), c);
    let el = div()
        .id(id)
        .relative()
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(size.gap()))
        .h(px(size.height()))
        .px(px(if square { 0. } else { size.pad() }))
        .when(square, |d| d.w(px(size.height())))
        .rounded(tokens::r(tokens::R_CONTROL))
        .border_1()
        .border_color(edge_colour)
        .text_color(text_ink)
        .text_size(px(size.text()))
        .font_weight(FontWeight::MEDIUM)
        .when(style == Style::Primary, |d| d.bg(c(palette().accent)))
        // An enabled Primary stands off the page: a faint edge toward its ink and a soft
        // shadow, so a pale accent still reads as a live button and not a dimmed one.
        .when(style == Style::Primary && !look.disabled, |d| {
            let p = palette();
            d.border_color(mix(c(p.accent), c(p.accent_on), 0.3))
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.35),
                    offset: gpui::point(px(0.), px(2.)),
                    blur_radius: px(8.),
                    spread_radius: px(0.),
                    inset: false,
                }])
        })
        .when(style == Style::Primary, |d| {
            d.focus_visible(|s| s.shadow(focus_ring(palette().focus)))
        })
        .when(style != Style::Primary, |d| {
            d.focus_visible(|s| s.border_color(c(palette().focus)))
        });
    if look.disabled {
        // A disabled Primary sinks into the page: its fill leans toward the background as well
        // as being faded, so it can't be taken for the accent at rest.
        let sunk = (style == Style::Primary)
            .then(|| mix(c(palette().accent), c(palette().background), 0.6));
        return el
            .when_some(sunk, |d, fill| d.bg(fill))
            .opacity(crate::theme::DISABLED)
            .cursor_default()
            .tab_stop(false)
            .children(
                look.icon
                    .map(|name| crate::widgets::icons::line(name, size.icon(), text_ink)),
            )
            .children(text);
    }
    let hover = hover_colour(style);
    let layer = hover_fade(
        &key,
        || {
            div()
                .absolute()
                .inset_0()
                .rounded(tokens::r(tokens::R_CONTROL))
        },
        move |d, a| {
            d.bg(gpui::Hsla {
                a: hover.a * a,
                ..hover
            })
        },
    );
    let el = track_hover(el.cursor_pointer(), key.clone())
        .child(layer)
        .children(
            look.icon
                .map(|name| crate::widgets::icons::line(name, size.icon(), text_ink)),
        )
        .children(text);
    press(el, &key, |d| d.top(px(1.)))
}

#[cfg(test)]
mod tests;

/// A tab-row action: a Secondary Medium button with `icon` and `label`, or, when `compact`, the
/// icon alone with `label` as its tooltip. The caller attaches the click.
pub(crate) fn tab_action(
    id: impl Into<ElementId>,
    label: &'static str,
    icon: &'static str,
    compact: bool,
) -> Stateful<Div> {
    let look = Look::new(Style::Secondary, Size::Medium).icon(icon);
    if compact {
        icon_only(id, look).tooltip(crate::widgets::tooltip::tip(label))
    } else {
        button(id, label, look)
    }
}
