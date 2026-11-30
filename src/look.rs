//! The runtime look state the launcher's pages and the Windows setup window share: whether the
//! frame being built draws the setup window's glass look or the launcher's flat pages, the glass
//! corners' radius, and the colours for the player's accent. The launcher's own pages are flat;
//! the setup window still asks for the glass one.
use gpui::{rgb, Hsla};
use std::cell::Cell;

use crate::paint::palette;
use sunrise_launcher_theme::glass::Glass;

thread_local! {
    /// Whether this frame's pages draw the glass look (the dark appearance).
    static ON: Cell<bool> = const { Cell::new(false) };
    /// Its corners' radius.
    static CORNERS: Cell<f32> = const { Cell::new(0.) };
    /// The look's colours for the player's accent.
    static LOOK: Cell<Glass> = Cell::new(Glass::default_look());
}

/// Whether the pages being built draw the glass look: helpers with no theme at hand ask.
pub fn on() -> bool {
    ON.get()
}

/// Set as each frame's pages start being built.
#[cfg_attr(not(windows), allow(dead_code))] // the Windows setup window
pub fn set_on(on: bool) {
    ON.set(on);
    crate::glass::set_outline(on);
}

/// A corner of the glass parts: square, as the Outline look draws them (`docs/design-system.md`).
pub fn rad(r: f32) -> f32 {
    let r = if on() { CORNERS.get() } else { r };
    r * crate::tokens::roundness()
}

/// Set as each frame's pages start being built: the colours for the player's accent.
#[cfg_attr(not(windows), allow(dead_code))] // the Windows setup window
pub fn set_look(look: Glass) {
    LOOK.set(look);
}

/// The theme's text colour at `a`: the glass look's ink and fills, whatever the theme.
pub fn white(a: f32) -> Hsla {
    color(palette().text).opacity(a)
}

/// A colour of the look (`0xrrggbb`).
pub fn color(c: u32) -> Hsla {
    rgb(c).into()
}
