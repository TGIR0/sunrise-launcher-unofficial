//! The code in the centre of the sign-in sheet: where to enter it, and the chip that shows it,
//! big in mono, as it is while it waits, while Microsoft is asked for it, once it is used, and
//! after it died.
use super::*;
use crate::widgets::focus::c;
use std::cell::RefCell;

/// Where Microsoft sends players to enter a code, for the line shown before the code arrives.
pub(super) const USUAL_PAGE: &str = "https://www.microsoft.com/link";

/// The chip's height.
const HEIGHT: f32 = 72.;
/// The room a character takes, about, at the chip's size: a dot stands in for each one while
/// Microsoft is asked.
const CELL: f32 = crate::tokens::DISPLAY * 0.6;

thread_local! {
    /// The last code shown, kept after Microsoft took it (or it died) so the chip can stay.
    static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Notes the code on screen.
pub(super) fn remember(code: &str) {
    LAST.with_borrow_mut(|last| {
        if last.as_deref() != Some(code) {
            *last = Some(code.to_string());
        }
    });
}

/// Drops the code: a new sign-in has none yet.
pub(super) fn forget() {
    LAST.with_borrow_mut(|last| *last = None);
}

/// The code last shown, if this sign-in had one.
pub(super) fn last() -> Option<String> {
    LAST.with_borrow(|last| last.clone())
}

/// What the chip shows.
pub(super) enum Chip<'a> {
    /// Microsoft is asked for a code: dots where it will be.
    Waiting,
    /// The code to enter, with its copy button.
    Live(&'a str),
    /// The code Microsoft took, quiet while the sign-in goes on.
    Used(String),
    /// A code that no longer works: dimmed and struck through.
    Dead(String),
}

/// "Enter this code at microsoft.com/link", centred, the page in the text colour and bold.
pub(super) fn enter_at(link: &str) -> Div {
    let p = palette();
    let template = tr("Enter this code at {link}");
    let bold = template.find("{link}").map(|at| at..at + link.len());
    let text = template.replacen("{link}", link, 1);
    let styled = gpui::StyledText::new(text).with_highlights(bold.map(|range| {
        (
            range,
            gpui::HighlightStyle {
                color: Some(c(p.text)),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    }));
    div()
        .w_full()
        .text_center()
        .text_size(px(crate::tokens::LABEL))
        .text_color(rgb(p.muted))
        .child(styled)
}

/// The chip: the code in its groups, centred on the sheet's sunken field, with the copy button
/// at its right while the code can be used.
pub(super) fn chip(shown: Chip<'_>) -> Div {
    let p = palette();
    let (letters, ink, struck, copy) = match shown {
        Chip::Waiting => (None, c(p.muted), false, None),
        Chip::Live(code) => (
            Some(code.to_string()),
            c(p.text),
            false,
            Some(code.to_string()),
        ),
        Chip::Used(code) => (Some(code), c(p.muted), false, None),
        Chip::Dead(code) => (Some(code), c(p.muted).opacity(0.7), true, None),
    };
    let groups: Vec<AnyElement> = match letters {
        Some(code) => groups(&code)
            .into_iter()
            .map(|group| letters_of(&group, struck))
            .collect(),
        None => vec![dots(4, ink), dots(4, ink)],
    };
    div()
        .relative()
        .w_full()
        .h(px(HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .px(px(56.))
        .rounded(crate::tokens::r(crate::tokens::R_CARD))
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.background))
        .font_family(crate::theme::MONO)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(crate::tokens::DISPLAY))
        .line_height(px(36.))
        .text_color(ink)
        .child(div().flex().items_center().gap(px(18.)).children(groups))
        .children(copy.map(|code| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(12.))
                .flex()
                .items_center()
                .child(crate::widgets::motion_bits::copy_icon("owner-copy", code))
        }))
}

/// The code as it is read out: an eight-letter code as two groups of four (`5BDV 5F5P`), any
/// other as it came.
pub(super) fn groups(code: &str) -> Vec<String> {
    let letters: Vec<char> = code.chars().collect();
    if letters.len() == 8 && letters.iter().all(char::is_ascii_alphanumeric) {
        vec![letters[..4].iter().collect(), letters[4..].iter().collect()]
    } else {
        vec![code.to_string()]
    }
}

/// One group, its letters a little apart, with a line through it when the code died.
fn letters_of(group: &str, struck: bool) -> AnyElement {
    let strike = struck.then(|| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-2.))
            .right(px(-2.))
            .flex()
            .items_center()
            .child(
                div()
                    .w_full()
                    .h(px(2.))
                    .bg(c(palette().danger).opacity(0.5)),
            )
    });
    div()
        .relative()
        .flex()
        .gap(px(3.))
        .children(group.chars().map(|letter| div().child(letter.to_string())))
        .children(strike)
        .into_any_element()
}

/// `count` dots in a group, one where each letter will be.
fn dots(count: usize, ink: Hsla) -> AnyElement {
    div()
        .flex()
        .gap(px(3.))
        .children((0..count).map(|_| {
            div()
                .w(px(CELL))
                .h(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(5.)).rounded(px(1.)).bg(ink.opacity(0.6)))
        }))
        .into_any_element()
}
