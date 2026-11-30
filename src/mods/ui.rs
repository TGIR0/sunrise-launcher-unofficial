//! Small pieces the three Mods screens share. Colours are the launcher's (`crate::frame`).
use super::*;
use crate::paint::palette;
use std::path::PathBuf;
use std::rc::Rc;

pub(super) use crate::widgets::focus::c;

pub(super) fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(tokens::SMALL))
        .text_color(c(palette().muted))
        .child(text.into())
}

/// `muted` text a reader may want to copy: an error, a reason, a note.
pub(super) fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(tokens::SMALL))
        .text_color(c(palette().muted))
        .child(crate::selectable::selectable(text))
}

/// A control that can't be used now: drawn dim, with no handler.
pub(super) fn dim(b: Stateful<Div>) -> Stateful<Div> {
    b.opacity(0.45).cursor_default().tab_stop(false)
}

pub(super) use crate::mod_icons::tile;

/// Prefer the catalogue picture, then the exact installed package's validated artwork.
pub(super) fn mod_artwork(
    catalogue: Option<PathBuf>,
    package: Option<std::sync::Arc<gpui::Image>>,
) -> Option<gpui::ImageSource> {
    catalogue
        .map(Into::into)
        .or_else(|| package.map(Into::into))
}

/// How many tiles fit side by side in a grid `width` wide: a tile never gets narrower than its
/// name and two lines of summary need.
pub(super) fn tile_columns(width: f32) -> usize {
    (((width + 12.) / 236.).floor() as usize).clamp(1, 4)
}

/// What a tile says of its mod: the project id (for the fallback artwork), name, author and
/// summary.
pub(super) struct TileText<'a> {
    pub project: &'a str,
    pub name: &'a str,
    pub author: &'a str,
    pub summary: &'a str,
}

/// One mod in Discover's grid: artwork beside its name and author, two lines of what it is, then
/// `foot` (its version and fit) with the control at the end. Every tile in a row is as tall as the
/// tallest, so the controls line up.
pub(super) fn browse_tile(
    id: impl Into<ElementId>,
    picture: Option<impl Into<gpui::ImageSource>>,
    text: TileText<'_>,
    foot: Div,
    control: Option<AnyElement>,
    note: Option<String>,
) -> Stateful<Div> {
    let TileText {
        project,
        name,
        author,
        summary,
    } = text;
    let head = tile_head(picture, project, name, author);
    let lines = 2. * tokens::LABEL * 1.45;
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .rounded(crate::tokens::r(crate::tokens::R_CARD))
        .border_1()
        .border_color(palette().input_edge())
        .bg(palette().card())
        .cursor_pointer()
        .hover(|s| s.border_color(c(palette().muted)))
        .tab_index(0)
        .seen()
        .focus_visible(|s| s.border_color(c(palette().focus)))
        .child(head)
        .child(
            div()
                .min_h(px(lines))
                .text_size(px(tokens::LABEL))
                .text_color(c(palette().muted))
                .line_clamp(2)
                .text_ellipsis()
                .child(summary.to_owned()),
        )
        .children(note.map(|note| {
            muted(note.clone())
                .id("note")
                .line_clamp(2)
                .text_ellipsis()
                .tooltip(crate::widgets::tooltip::tip(note))
        }))
        .child(
            div()
                .mt_auto()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .min_w_0()
                .child(foot.flex_1().min_w_0())
                .children(control.map(|c| div().flex_none().child(c))),
        )
}

/// A tile's head: the artwork beside the name over the author.
fn tile_head(
    picture: Option<impl Into<gpui::ImageSource>>,
    project: &str,
    name: &str,
    author: &str,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_w_0()
        .child(tile(picture, project, name, 44.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(name.to_owned()),
                )
                .child(muted(author.to_owned()).truncate()),
        )
}

/// A tile's foot for a mod that fits: a green dot and the version, then what kind of mod it is
/// and, when the registry counts them, its downloads. One line that truncates when crowded.
pub(super) fn fit_foot(version: &str, kind: &str, downloads: Option<u64>) -> Div {
    let text = match downloads {
        Some(n) => format!("{version} · {kind} · {}", super::model::downloads(n)),
        None => format!("{version} · {kind}"),
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(tokens::SMALL))
        .text_color(c(palette().muted))
        .child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(c(palette().success)),
        )
        .child(div().truncate().child(text))
}

/// A tile's foot for a pack: a dot (green when it runs fully here, else the warning colour), how
/// well it runs when that is worth saying (`label`), its downloads and, for a data pack, how many
/// of the profile's worlds hold it. One line that truncates when crowded.
pub(super) fn pack_foot(works: bool, label: Option<&str>, downloads: u64, worlds: usize) -> Div {
    let mut parts: Vec<String> = label.map(str::to_owned).into_iter().collect();
    parts.push(super::model::downloads(downloads));
    match worlds {
        0 => {}
        1 => parts.push(tr("In 1 world").to_owned()),
        n => parts.push(trf("In {count} worlds", &[("count", &n.to_string())])),
    }
    let dot = if works {
        palette().success
    } else {
        palette().warning
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(tokens::SMALL))
        .text_color(c(palette().muted))
        .child(div().flex_none().size(px(7.)).rounded_full().bg(c(dot)))
        .child(div().truncate().child(parts.join(" · ")))
}

/// "Installed", where a card's control would be.
pub(super) fn added_mark() -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(tokens::LABEL))
        .text_color(c(palette().success))
        .child(crate::widgets::icons::named(
            "check",
            12.,
            c(palette().success),
        ))
        .child(tr("Installed"))
        .into_any_element()
}

/// A row's quiet status: a small glyph in `color` and a few words, never a sentence.
pub(super) fn status(icon: &'static str, label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(tokens::LABEL))
        .text_color(c(palette().muted))
        .child(crate::widgets::icons::line(icon, 14., c(color)))
        .child(label.into())
}

pub(super) fn card() -> Div {
    div()
        .rounded(crate::tokens::r(crate::tokens::R_CARD))
        .border_1()
        .border_color(palette().rule())
        .bg(palette().card())
}

/// For the row or control a page was opened at: moves `scroll` until the row is in view, puts the
/// keyboard on `focus` when it has one, and then marks `done`. Laid over the row, it takes no
/// room.
pub(crate) fn reveal(
    scroll: gpui::ScrollHandle,
    done: Rc<std::cell::Cell<bool>>,
    focus: Option<FocusHandle>,
) -> impl IntoElement {
    reveal_in(scroll, done, focus, None)
}

/// Like [`reveal`], for a row inside a culled list whose unmeasured heights can shrink or grow
/// while scrolling to it: adjusts the scroll offset until the row is visible and `cull` has
/// settled, and only then marks `done`.
pub(super) fn reveal_in(
    scroll: gpui::ScrollHandle,
    done: Rc<std::cell::Cell<bool>>,
    focus: Option<FocusHandle>,
    cull: Option<crate::cull::Cull>,
) -> impl IntoElement {
    const ROOM: f32 = 24.;
    gpui::canvas(
        move |row: Bounds<gpui::Pixels>, window, cx| {
            if done.get() {
                return;
            }
            // A frame being drawn can't ask for the next one itself: that is asked after it.
            let again = |window: &mut Window, cx: &mut App| {
                let window = window.window_handle();
                cx.defer(move |cx| {
                    window.update(cx, |_, window, _| window.refresh()).ok();
                });
            };
            let view = scroll.bounds();
            // The page is not laid out before its first frame: wait for the next.
            if view.size.height <= px(0.) {
                return again(window, cx);
            }
            let settled = cull.as_ref().is_none_or(crate::cull::Cull::settled);
            let lift = if row.top() < view.top() {
                if row.bottom() > view.bottom() {
                    px(0.)
                } else {
                    row.top() - view.top() - px(ROOM)
                }
            } else if row.bottom() > view.bottom() {
                if row.size.height > view.size.height {
                    row.top() - view.top()
                } else {
                    row.bottom() - view.bottom() + px(ROOM)
                }
            } else {
                px(0.)
            };
            if lift != px(0.) {
                let at = scroll.offset();
                let max_y = scroll.max_offset().y;
                let target_y = (at.y - lift).clamp(-max_y, px(0.));
                if (target_y - at.y).abs() > px(0.5) {
                    scroll.set_offset(gpui::point(at.x, target_y));
                    return again(window, cx);
                }
                if !settled {
                    return again(window, cx);
                }
            } else if !settled {
                return again(window, cx);
            }
            done.set(true);
            if let Some(focus) = &focus {
                focus.focus(window, cx);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_artwork_prefers_catalogue_then_package_then_placeholder() {
        let listed = PathBuf::from("source-icon.png");
        let package = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![]));
        assert!(matches!(
            mod_artwork(Some(listed), Some(package.clone())),
            Some(gpui::ImageSource::Resource(_))
        ));
        assert!(
            matches!(mod_artwork(None, Some(package.clone())), Some(gpui::ImageSource::Image(image)) if std::sync::Arc::ptr_eq(&image, &package))
        );
        assert!(mod_artwork(None, None).is_none());
    }
}
