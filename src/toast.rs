//! What the launcher just did, said for 4.2 s each, errors for 8 s over up to three lines (the mockup's `say`): a column of cards in the
//! window's top-right corner, newest on top, over every page and dialog, each drawn by
//! `widgets::feedback::toast_card`, its path or command in mono. A new card slides in from the
//! edge at the top and the others slide down a place; each keeps its own time, which holds while
//! the pointer is on that card, and slides back out when it is up or the card is clicked, the
//! ones below moving up. Four stay at most; a fifth sends the oldest out. Saying a line that is
//! showing already starts that card over at the top.
//!
//! Any handler can say something, even one with only `&mut App`: the line waits here, wakes the
//! launcher's drain (`wake.rs`), which draws it, then lets it go.

use super::*;

use crate::widgets::feedback::Tone;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

mod layer;
mod undo;
pub(crate) use layer::{redraw, set_top_extra, Layer};
use undo::ToastAction;
pub(crate) use undo::{say_trashed, Then, Undo};

/// How long a line stays (`setTimeout(…, 4200)`).
const SHOWN: Duration = Duration::from_millis(4200);

/// How long an error stays, and a line with an action (Undo): longer, so there is time to read
/// a few lines of it, or to change one's mind.
const SHOWN_ERROR: Duration = Duration::from_millis(8000);

/// The most lines of text an error card shows; the rest is cut off with an ellipsis.
const ERROR_ROWS: usize = 3;

/// The height of one line of text in a card, and about how many characters fit across one.
const ROW_H: f32 = 18.;
const ROW_CHARS: usize = 50;

/// How long the card takes to slide in, and out again.
const SLIDE: sunrise_launcher_theme::Motion = sunrise_launcher_theme::MOVE;

/// How far the card slides from, past its place.
const SLIDE_PX: f32 = 24.;

/// A line's pieces: the words, and a path or command (`true`) set in mono.
type Parts = Vec<(String, bool)>;

/// One line of the stack: its pieces, when its 4.2 s started (moved on by the time it was held
/// under the pointer), its number (it keys the card's animations), since when it's held, and
/// since when it's sliding out.
struct Line {
    parts: Parts,
    /// What the line says it is: it picks the card's icon and colour.
    tone: Tone,
    /// How long it stays.
    shown: Duration,
    /// What the card's copy button copies (the full path it names), if it has one.
    copy: Option<String>,
    /// What its action button does (Undo), until it is pressed.
    action: Option<ToastAction>,
    since: Instant,
    n: u64,
    held: Option<Instant>,
    leaving: Option<Instant>,
    /// Counts each hold and release, so the countdown bar's animation restarts from where it was.
    segment: usize,
    /// The share of the time left when the bar last started running: its animation goes from
    /// here to empty, so a frame drawn part way through never moves its start.
    segment_left: f32,
    /// The place in the column the card was last drawn at (0 is the top), and the one before,
    /// so it can slide from one to the other when others come or go.
    slot: usize,
    from: usize,
    /// The top of that place, and of the one before (cards differ in height).
    top: f32,
    from_top: f32,
}

/// The lines showing, newest first.
static LINES: Mutex<Vec<Line>> = Mutex::new(Vec::new());

/// The number the next new line gets.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// The most lines that stay at once: a fifth sends the oldest out.
const MOST: usize = 4;

/// A one-line card's height (12 px of padding top and bottom, its line and border), and the gap
/// between cards. A taller card (an error) adds its extra lines, so each card's place is the sum
/// of the ones above it.
const CARD_H: f32 = 44.;
const GAP: f32 = 8.;

fn lines() -> MutexGuard<'static, Vec<Line>> {
    LINES.lock().unwrap_or_else(|e| e.into_inner())
}

fn say_parts(parts: Parts, copy: Option<String>) {
    say_tone(Tone::Info, parts, copy);
}

fn say_tone(tone: Tone, parts: Parts, copy: Option<String>) {
    say_line(tone, parts, copy, None);
}

/// How long a line stays: an error, or one with an action, longer.
fn shown_for(tone: Tone, action: Option<&ToastAction>) -> Duration {
    if tone == Tone::Danger || action.is_some() {
        SHOWN_ERROR
    } else {
        SHOWN
    }
}

fn say_line(tone: Tone, parts: Parts, copy: Option<String>, action: Option<ToastAction>) {
    {
        let mut lines = lines();
        let now = Instant::now();
        // A line with an Undo is never merged: each one puts back something else.
        let merges = |l: &Line| {
            l.leaving.is_none()
                && l.tone == tone
                && l.parts == parts
                && l.action.is_none()
                && action.is_none()
        };
        if let Some(at) = lines.iter().position(merges) {
            // Said again while still showing: the same card starts over, at the top.
            let mut l = lines.remove(at);
            l.copy = copy;
            l.since = now;
            l.held = l.held.map(|_| now);
            l.segment += 1;
            l.segment_left = 1.;
            lines.insert(0, l);
        } else {
            lines.insert(
                0,
                Line {
                    parts,
                    tone,
                    shown: shown_for(tone, action.as_ref()),
                    copy,
                    action,
                    since: now,
                    n: NEXT.fetch_add(1, Ordering::Relaxed),
                    held: None,
                    leaving: None,
                    segment: 0,
                    segment_left: 1.,
                    slot: 0,
                    from: 0,
                    top: 0.,
                    from_top: 0.,
                },
            );
            // Past the most, the oldest ones start to leave.
            for l in lines.iter_mut().filter(|l| l.leaving.is_none()).skip(MOST) {
                l.leaving = Some(now);
                l.held = None;
            }
        }
    }
    crate::wake::wake();
}

/// The pointer is on toast `n` (its time stops) or left it (its time goes on).
fn hold(n: u64, on: bool) {
    let mut lines = lines();
    if let Some(l) = lines.iter_mut().find(|l| l.n == n && l.leaving.is_none()) {
        match (on, l.held) {
            (true, None) => {
                l.held = Some(Instant::now());
                l.segment += 1;
            }
            (false, Some(from)) => {
                l.since += from.elapsed();
                l.held = None;
                l.segment += 1;
                l.segment_left = share_left(l.since, Instant::now(), l.shown);
            }
            _ => {}
        }
    }
}

/// Lets toast `n` go now: a click on it. It slides out from where it is.
fn dismiss(n: u64) {
    let mut lines = lines();
    if let Some(l) = lines.iter_mut().find(|l| l.n == n) {
        l.leaving.get_or_insert_with(Instant::now);
        l.held = None;
    }
}

/// Runs toast `n`'s action (its button was pressed) and lets the toast go: the action waits
/// for the launcher's drain ([`Launcher::toast_tick`]), which has the launcher to run it with.
fn act(n: u64) {
    let action = {
        let mut lines = lines();
        let Some(l) = lines.iter_mut().find(|l| l.n == n) else {
            return;
        };
        l.leaving.get_or_insert_with(Instant::now);
        l.held = None;
        l.action.take()
    };
    if let Some(action) = action {
        undo::pressed(action);
    }
    crate::wake::wake();
}

/// Says `text` now, on top of whatever was said before.
pub(super) fn say(text: impl Into<String>) {
    say_parts(vec![(text.into(), false)], None);
}

/// Says what went wrong: `text` in the error tone, up to three lines, held for 8 s, with a copy
/// button for the whole message.
pub(super) fn fail(text: impl Into<String>) {
    let text = text.into();
    say_tone(Tone::Danger, vec![(text.clone(), false)], Some(text));
}

/// Says `en` translated, its one `{hole}` filled with `value` in mono, wherever the language
/// puts it.
pub(super) fn say_with(en: &str, value: &str) {
    say_parts(parts_with(tr(en), value), None);
}

/// [`say_with`], with a copy button on the card that copies `full` (the whole path, where the
/// line shows it shortened).
pub(super) fn say_copyable(en: &str, value: &str, full: String) {
    say_parts(parts_with(tr(en), value), Some(full));
}

/// The longest start of a copy the toast shows, in characters, ellipsis included.
const COPIED_SHOWN: usize = 40;

/// Says a copy was made: [`copied`] for `text`, or that a picture was (no text). The clipboard
/// says it through this (`selectable::clipboard::say_copies_with`).
pub(crate) fn say_copy(text: Option<&str>) {
    match text {
        Some(text) => copied(text),
        None => say(tr("Copied the picture")),
    }
}

/// Says what was copied: "Copied" and the start of `text` in mono.
pub(super) fn copied(text: &str) {
    say_with("Copied {text}", &copied_preview(text));
}

/// The start of a copied `text` for the toast: its first line, a path with `~` for home, cut
/// on a character boundary to about 40 characters, with an ellipsis where something was left out.
fn copied_preview(text: &str) -> String {
    let text = text.trim();
    let first = text.lines().next().unwrap_or("").trim_end();
    let more = text.lines().nth(1).is_some();
    let first = if first.starts_with('/') && !first.contains(char::is_whitespace) {
        tilde(Path::new(first))
    } else {
        first.to_string()
    };
    if first.chars().nth(COPIED_SHOWN).is_none() {
        return if more { format!("{first}…") } else { first };
    }
    let end = first
        .char_indices()
        .nth(COPIED_SHOWN - 1)
        .map_or(first.len(), |(i, _)| i);
    format!("{}…", first[..end].trim_end())
}

/// `said`'s one `{hole}` filled with `value` in mono.
fn parts_with(said: &str, value: &str) -> Parts {
    match (said.find('{'), said.find('}')) {
        (Some(a), Some(b)) if a < b => [
            (said[..a].to_string(), false),
            (value.to_string(), true),
            (said[b + 1..].to_string(), false),
        ]
        .into_iter()
        .filter(|(p, _)| !p.trim().is_empty())
        .collect(),
        _ => vec![(said.to_string(), false)],
    }
}

/// A card's countdown bar: the share of its time left, whether the pointer holds it, which
/// hold or release this is, and the share the bar's animation starts from.
type Countdown = (f32, bool, usize, f32);

/// One line as the frame draws it.
struct Card {
    parts: Parts,
    tone: Tone,
    shown: Duration,
    /// The card's height, from its lines of text.
    height: f32,
    top: f32,
    from_top: f32,
    copy: Option<String>,
    /// Its action button's label, if it has one.
    action: Option<SharedString>,
    n: u64,
    leaving: bool,
    slot: usize,
    from: usize,
    /// None once it slides out.
    countdown: Option<Countdown>,
}

/// The lines still showing, newest first. Each one whose time is up starts to slide out, and
/// each that has slid out is gone.
fn cards() -> Vec<Card> {
    let mut lines = lines();
    let now = Instant::now();
    for l in lines.iter_mut() {
        if l.leaving.is_none() && l.held.is_none() && l.since.elapsed() >= l.shown {
            l.leaving = Some(now);
        }
    }
    lines.retain(|l| l.leaving.is_none_or(|at| at.elapsed() < SLIDE.duration()));
    let mut next_top = 0.;
    lines
        .iter_mut()
        .enumerate()
        .map(|(i, l)| {
            let height = card_height(&l.parts, l.tone);
            let top = next_top;
            next_top += height + GAP;
            if l.slot != i || (l.top - top).abs() > 0.5 {
                l.from = l.slot;
                l.from_top = l.top;
                l.slot = i;
                l.top = top;
                // Moving rebuilds the card, its countdown bar with it: the bar goes on from the
                // time actually left, not from the start of its run.
                if l.held.is_none() {
                    l.segment += 1;
                    l.segment_left = share_left(l.since, now, l.shown);
                }
            }
            let countdown = l.leaving.is_none().then(|| {
                let left = share_left(l.since, l.held.unwrap_or(now), l.shown);
                (left, l.held.is_some(), l.segment, l.segment_left)
            });
            Card {
                parts: l.parts.clone(),
                tone: l.tone,
                shown: l.shown,
                height,
                top: l.top,
                from_top: l.from_top,
                copy: l.copy.clone(),
                action: l.action.as_ref().map(ToastAction::label),
                n: l.n,
                leaving: l.leaving.is_some(),
                slot: l.slot,
                from: l.from,
                countdown,
            }
        })
        .collect()
}

/// The share of a toast's time left at `now`, for one that started at `since` and stays `shown`.
fn share_left(since: Instant, now: Instant, shown: Duration) -> f32 {
    let spent = now.saturating_duration_since(since);
    (1. - spent.as_secs_f32() / shown.as_secs_f32()).clamp(0., 1.)
}

/// How many lines of text a card shows: one, except for an error, which wraps to three.
fn card_rows(parts: &Parts, tone: Tone) -> usize {
    if tone != Tone::Danger {
        return 1;
    }
    let text: String = parts
        .iter()
        .map(|(t, _)| t.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let rows: usize = text
        .lines()
        .map(|l| l.chars().count().div_ceil(ROW_CHARS).max(1))
        .sum();
    rows.clamp(1, ERROR_ROWS)
}

/// A card's height: the one-line card, and a line more for each extra row.
fn card_height(parts: &Parts, tone: Tone) -> f32 {
    CARD_H + (card_rows(parts, tone) - 1) as f32 * ROW_H
}

/// `/Users/me/x` as `~/x`, as the mockup writes folders.
pub(super) fn tilde(path: &Path) -> String {
    let shown = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && shown.starts_with(&home) => {
            format!("~{}", &shown[home.len()..])
        }
        _ => shown,
    }
}

/// Opens `path` in the system's file manager (or its app), and says so.
pub(super) fn open(cx: &mut App, path: &Path) {
    cx.open_with_system(path);
    say_copyable("Opened {path}", &tilde(path), path.display().to_string());
}

impl Launcher {
    /// From the drain: runs what a toast's button asked for, and when the stack changed (a new
    /// line, one sliding out, one gone, or the order), the toasts' own view (`Layer`) draws it
    /// again; the launcher under it doesn't.
    pub(super) fn toast_tick(&mut self, cx: &mut Context<Self>) {
        for action in undo::take_pressed() {
            self.run_toast_action(action, cx);
        }
        let now: Vec<(u64, bool)> = cards().iter().map(|c| (c.n, c.leaving)).collect();
        if now != self.toast_seen {
            self.toast_seen = now;
            redraw(self.toast_layer.as_ref(), cx);
        }
    }
}

/// The column of cards, newest on top, none once they are all gone. Each card sits at its
/// slot's place; when its slot changed it slides there from the old one.
fn toast_stack(top: f32, layer: Option<gpui::WeakEntity<Layer>>) -> Option<Div> {
    let cards = cards();
    if cards.is_empty() {
        return None;
    }
    let height = cards.last().map_or(0., |c| c.top + c.height);
    let mut column = div()
        .absolute()
        .top(px(top))
        .right(px(crate::tokens::FRAME_INSET))
        .w(px(420.))
        .h(px(height));
    for card in cards {
        let (n, slot, from) = (card.n, card.slot, card.from);
        let (top_now, top_from) = (card.top, card.from_top);
        let place = div()
            .absolute()
            .right(px(0.))
            .top(px(top_now))
            .child(toast_card(card, layer.clone()));
        column = column.child(if from != slot && crate::motion::arrivals() {
            place
                .with_animation(
                    ElementId::named_usize(format!("toast-move-{n}"), slot),
                    crate::motion::eased(SLIDE),
                    move |d, t| d.top(px(top_from + (top_now - top_from) * t)),
                )
                .into_any_element()
        } else {
            place.into_any_element()
        });
    }
    Some(column)
}

/// The card for one line: the shared toast card, with the line's pieces inside it, sliding in
/// and out and taking the pointer's click and hold.
fn toast_card(card: Card, layer: Option<gpui::WeakEntity<Layer>>) -> impl IntoElement {
    let Card {
        parts,
        copy,
        action,
        n,
        leaving,
        countdown,
        tone,
        shown,
        height,
        ..
    } = card;
    let p = crate::paint::palette();
    let line = toast_line(parts, tone);
    // The bar shrinks over the time left, and waits while the pointer holds the card. Under
    // reduced motion there is none: the card is simply there, then not.
    let timer = countdown
        .filter(|_| !crate::motion::still())
        .map(|(left, held, segment, from)| {
            // Running, the bar animates from where this run started; held, it shows the time
            // actually left, which is where that animation had got to.
            let running = (!held).then(|| {
                (
                    ElementId::named_usize(format!("toast-timer-{n}"), segment),
                    shown.mul_f32(from),
                )
            });
            crate::widgets::feedback::toast_timer(tone, if held { left } else { from }, running)
        });
    // The copy button at the right copies what the line names, and keeps the toast up: only a
    // click on the toast itself lets it go.
    let copy = copy.map(|text| crate::widgets::motion_bits::copy_icon("toast-copy", text));
    let action = action.map(|label| action_button(n, label, layer.clone()));
    let content = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .child(line.flex_1())
        .children(copy)
        .children(action);
    let card = crate::widgets::feedback::toast_card(tone, content.into_any_element())
        .children(timer)
        .id(ElementId::named_usize("toast", n as usize))
        .h(px(height))
        .relative()
        .occlude()
        .cursor_pointer()
        .on_hover({
            let layer = layer.clone();
            move |on, window, cx| {
                hold(n, *on);
                redraw(layer.as_ref(), cx);
                window.refresh();
            }
        })
        .on_click(move |_, window, cx| {
            dismiss(n);
            redraw(layer.as_ref(), cx);
            window.refresh();
        })
        .hover(move |s| s.bg(gpui::rgb(p.hover)));
    // In from the right edge as it arrives, back out the same way as it goes; under reduced
    // motion it is simply there, then not.
    if leaving {
        card.with_animation(
            ElementId::named_usize("toast-out", n as usize),
            crate::motion::eased(SLIDE),
            |d, t| d.opacity(1. - t).left(px(SLIDE_PX * t)),
        )
    } else {
        card.with_animation(
            ElementId::named_usize("toast", n as usize),
            crate::motion::eased(SLIDE),
            |d, t| d.opacity(t).left(px(SLIDE_PX * (1. - t))),
        )
    }
}

/// A toast's words: an info line is one line, never taller (a part too long for the card is cut
/// off with an ellipsis, a mono part in the accent ink); an error wraps over up to three lines,
/// the rest cut off.
fn toast_line(parts: Parts, tone: Tone) -> Div {
    let p = crate::paint::palette();
    if tone == Tone::Danger {
        let text: String = parts
            .iter()
            .map(|(t, _)| t.trim())
            .collect::<Vec<_>>()
            .join(" ");
        div()
            .min_w_0()
            .overflow_hidden()
            .line_height(px(ROW_H))
            .line_clamp(ERROR_ROWS)
            .child(text)
    } else {
        let mut line = div()
            .flex()
            .items_baseline()
            .gap_x(px(6.))
            .min_w_0()
            .overflow_hidden()
            .line_height(px(ROW_H))
            .whitespace_nowrap();
        for (part, mono) in parts {
            let part = part.trim().to_string();
            line = line.child(if mono {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(crate::theme::MONO)
                    .text_color(gpui::rgb(p.accent_ink))
                    .child(part)
            } else {
                div().min_w_0().truncate().child(part)
            });
        }
        line
    }
}

/// A card's action button (Undo): a small ghost button at the right, as tall as the line it
/// sits on. A press runs the action and lets the toast go.
fn action_button(
    n: u64,
    label: SharedString,
    layer: Option<gpui::WeakEntity<Layer>>,
) -> impl IntoElement {
    use crate::widgets::button::{button, Look, Size, Style};
    button(
        ElementId::named_usize("toast-action", n as usize),
        label,
        Look::new(Style::Ghost, Size::Small),
    )
    // The card keeps its one-line height.
    .my(px(-5.))
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        act(n);
        redraw(layer.as_ref(), cx);
        window.refresh();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines are a process-wide static, so each test takes this and starts from none.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn fresh() -> MutexGuard<'static, ()> {
        let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        lines().clear();
        guard
    }

    /// The number of the line that says `text`.
    fn n_of(text: &str) -> u64 {
        let lines = lines();
        let line = lines
            .iter()
            .find(|l| l.parts.first().is_some_and(|(t, _)| t == text))
            .expect("the line was said");
        line.n
    }

    /// Ages the line `n` by `by`, as if it had been showing that much longer.
    fn age(n: u64, by: Duration) {
        let mut lines = lines();
        let line = lines
            .iter_mut()
            .find(|l| l.n == n)
            .expect("the line exists");
        line.since -= by;
    }

    /// The slide out of line `n` is over.
    fn slid_out(n: u64) {
        let mut lines = lines();
        let line = lines
            .iter_mut()
            .find(|l| l.n == n)
            .expect("the line exists");
        *line.leaving.as_mut().expect("it is leaving") -= SLIDE.duration() * 2;
    }

    fn texts() -> Vec<String> {
        cards()
            .into_iter()
            .map(|c| c.parts.into_iter().map(|(t, _)| t).collect())
            .collect()
    }

    #[test]
    fn the_card_shows_while_a_line_is_said_and_goes_when_it_expires_or_is_clicked() {
        let _one = fresh();
        say("Copied it");
        let n = n_of("Copied it");
        assert!(toast_stack(0., None).is_some());
        // Held under the pointer, its time does not run out.
        hold(n, true);
        age(n, SHOWN + Duration::from_secs(1));
        assert!(toast_stack(0., None).is_some());
        assert!(cards().iter().all(|c| !c.leaving));
        hold(n, false);
        // Released, the 4.2 s are long past: it slides out, then it's gone.
        age(n, SHOWN + Duration::from_secs(1));
        assert!(cards().iter().all(|c| c.leaving));
        // The pointer can't catch it on the way out.
        hold(n, true);
        slid_out(n);
        assert!(toast_stack(0., None).is_none());
        say("Copied again");
        assert!(toast_stack(0., None).is_some());
        let again = n_of("Copied again");
        dismiss(again);
        assert!(cards().iter().all(|c| c.leaving));
        slid_out(again);
        assert!(toast_stack(0., None).is_none());
    }

    #[test]
    fn an_error_is_taller_stays_longer_and_pushes_the_card_below_down() {
        let _one = fresh();
        say("below");
        let long = "Couldn't save the list because the folder cannot be written to. ".repeat(4);
        fail(long);
        let showing = cards();
        assert_eq!(showing[0].tone, Tone::Danger);
        assert_eq!(showing[0].shown, SHOWN_ERROR);
        assert_eq!(showing[0].height, CARD_H + 2. * ROW_H);
        assert_eq!(showing[1].tone, Tone::Info);
        assert_eq!(showing[1].top, showing[0].height + GAP);
        // Past 4.2 s it is still there; past its own time it goes.
        let n = showing[0].n;
        age(n, SHOWN + Duration::from_secs(1));
        assert!(!cards()[0].leaving);
        age(n, SHOWN_ERROR);
        assert!(cards()[0].leaving);
    }

    #[test]
    fn an_undo_holds_the_card_longer_and_its_press_waits_for_the_drain() {
        let _one = fresh();
        undo::take_pressed();
        let undo = Undo {
            items: vec![sunrise_launcher::desktop_seams::restore::Trashed::at(
                std::path::PathBuf::from("/nowhere/World"),
                0,
            )],
            name: "World".into(),
            then: Then::Worlds,
        };
        say_trashed("World is in the Trash", undo);
        let showing = cards();
        assert_eq!(showing[0].shown, SHOWN_ERROR);
        assert!(showing[0].action.is_some());
        act(showing[0].n);
        assert!(cards()[0].leaving);
        assert!(cards()[0].action.is_none(), "pressed once, it's gone");
        assert_eq!(undo::take_pressed().len(), 1);
        assert!(undo::take_pressed().is_empty());
    }

    #[test]
    fn two_lines_show_together_newest_first() {
        let _one = fresh();
        say("first");
        say("second");
        assert_eq!(texts(), ["second", "first"]);
        let showing = cards();
        assert_eq!([showing[0].slot, showing[1].slot], [0, 1]);
        // The older one moved down from the top.
        assert_eq!(showing[1].from, 0);
    }

    #[test]
    fn a_new_line_does_not_restart_the_older_ones_time() {
        let _one = fresh();
        say("first");
        cards();
        let n = n_of("first");
        age(n, SHOWN / 2);
        say("second");
        let first = cards().into_iter().find(|c| c.n == n).expect("still shown");
        let (left, _, _, from) = first.countdown.expect("counting down");
        assert!((0.4..0.6).contains(&left), "half its time is left: {left}");
        // The bar, rebuilt in its new place, goes on from there, not from full.
        assert!((from - left).abs() < 0.05, "the bar starts at {from}");
    }

    #[test]
    fn the_same_line_said_again_starts_over_at_the_top() {
        let _one = fresh();
        say("a");
        say("b");
        let a = n_of("a");
        age(a, Duration::from_millis(3000));
        say("a");
        assert_eq!(texts(), ["a", "b"]);
        assert_eq!(n_of("a"), a);
        // Its 4.2 s start over.
        assert!(lines()[0].since.elapsed() < Duration::from_millis(1000));
    }

    #[test]
    fn one_line_expiring_leaves_the_other_showing() {
        let _one = fresh();
        say("old");
        say("new");
        let old = n_of("old");
        age(old, SHOWN * 2);
        let showing = cards();
        assert!(showing[1].leaving && !showing[0].leaving);
        slid_out(old);
        assert_eq!(texts(), ["new"]);
    }

    #[test]
    fn holding_one_line_does_not_hold_the_other() {
        let _one = fresh();
        say("held");
        say("free");
        let (held, free) = (n_of("held"), n_of("free"));
        hold(held, true);
        age(held, SHOWN * 2);
        age(free, SHOWN * 2);
        let showing = cards();
        assert!(!showing[1].leaving, "the held one stays");
        assert!(showing[0].leaving, "the other runs out");
    }

    #[test]
    fn a_fifth_line_sends_the_oldest_out() {
        let _one = fresh();
        for text in ["1", "2", "3", "4"] {
            say(text);
        }
        assert!(cards().iter().all(|c| !c.leaving));
        say("5");
        let showing = cards();
        assert_eq!(showing.len(), 5);
        assert!(showing[4].leaving);
        assert!(showing[..4].iter().all(|c| !c.leaving));
        slid_out(n_of("1"));
        assert_eq!(texts(), ["5", "4", "3", "2"]);
    }

    #[test]
    fn the_hole_is_set_in_mono_between_the_words() {
        assert_eq!(
            parts_with("Copied {text}", "AB12-CD"),
            vec![
                ("Copied ".to_string(), false),
                ("AB12-CD".to_string(), true)
            ]
        );
        assert_eq!(
            parts_with("Opened {path} now", "~/x"),
            vec![
                ("Opened ".to_string(), false),
                ("~/x".to_string(), true),
                (" now".to_string(), false)
            ]
        );
    }

    #[test]
    fn a_copy_shows_its_first_line_cut_to_forty_characters() {
        assert_eq!(copied_preview("AB12-CD\n"), "AB12-CD");
        assert_eq!(
            copied_preview(&"x".repeat(200)),
            format!("{}…", "x".repeat(39))
        );
        assert_eq!(copied_preview(&"é".repeat(40)), "é".repeat(40));
        assert_eq!(
            copied_preview(&"é".repeat(41)),
            format!("{}…", "é".repeat(39))
        );
        assert_eq!(copied_preview("error: one\n  two\nthree\n"), "error: one…");
        assert_eq!(copied_preview("\n\nerror\n"), "error");
        assert_eq!(copied_preview(""), "");
        assert_eq!(copied_preview("/srv/a b/c"), "/srv/a b/c");
    }
}
