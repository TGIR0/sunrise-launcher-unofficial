//! Text entry: the input box and the search field with its key hint.
use super::focus::c;
use super::*;
use crate::paint::palette;
use crate::tokens;
use crate::widgets::icons::line as icon;

/// The theme the shared text field draws with, in this look's colours.
pub(crate) fn field_theme(mut t: crate::theme::Theme) -> crate::theme::Theme {
    t.ink = c(palette().text);
    t.muted = c(palette().muted);
    t.glass = false;
    t
}

/// The edge a field draws: `danger` when invalid (over focus), else the focus ring, else `line`.
fn edge(focused: bool, invalid: bool) -> u32 {
    let p = palette();
    if invalid {
        p.danger
    } else if focused {
        p.focus
    } else {
        p.line
    }
}

/// The frame a line_edit sits in: a field `FIELD` tall, `field` fill, a 1 px edge, body text. The
/// caller puts the line_edit (or its text) inside it.
pub(crate) fn field_box(focused: bool, invalid: bool) -> Div {
    let p = palette();
    div()
        .flex()
        .items_center()
        .h(px(tokens::FIELD))
        .px(px(12.))
        .overflow_hidden()
        .rounded(tokens::r(tokens::R_CONTROL))
        .bg(c(p.field))
        .border_1()
        .border_color(c(edge(focused, invalid)))
        .text_size(px(tokens::BODY))
        .text_color(c(p.text))
}

/// A search field: a magnifier, then `slot` (the line_edit or a label) filling the room between,
/// then the key hint at the end when there is one (`Ctrl K`, `Esc`). `slot` is passed in rather
/// than appended, so the key chip stays last.
pub(crate) fn search_box(
    focused: bool,
    key_hint: Option<SharedString>,
    slot: impl IntoElement,
) -> Div {
    let has_key = key_hint.is_some();
    field_box(focused, false)
        .gap(px(8.))
        .pr(px(if has_key { 6. } else { 12. }))
        .child(icon("search-01", 16., c(palette().muted)))
        .child(div().flex_1().min_w_0().overflow_hidden().child(slot))
        .when_some(key_hint, |d, key| d.child(key_chip(key)))
}

/// A key hint: its label in a 1 px `line` outline, no fill, small caption text.
pub(crate) fn key_chip(label: impl Into<SharedString>) -> Div {
    let p = palette();
    div()
        .flex_none()
        .whitespace_nowrap()
        .px(px(6.))
        .py(px(1.))
        .rounded(tokens::r(tokens::R_SMALL))
        .border_1()
        .border_color(c(p.line))
        .text_size(px(tokens::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(p.muted))
        .child(label.into())
}

/// True when every word of `query` (already lower-cased) is in one of `fields`: what a search
/// field over a list keeps.
pub(crate) fn search_matches(query: &str, fields: &[&str]) -> bool {
    query.is_empty()
        || query.split_whitespace().all(|word| {
            fields
                .iter()
                .any(|field| field.to_lowercase().contains(word))
        })
}
