//! The toasts' own view, drawn over the launcher's. A card's slide, fade and timer bar draw
//! frames for this column alone: inside the launcher's view each of those frames rebuilt the
//! whole window (banner, lists, sidebar), which is what made several toasts at once stutter.
use super::*;
use gpui::{Context, Render, WeakEntity, Window};
use std::sync::atomic::AtomicU32;

/// Extra top inset while the status strip is shown at the top of the panel, so toasts never cover
/// its Stop button or progress readout.
static TOP_EXTRA: AtomicU32 = AtomicU32::new(0);

/// Records the status strip's height (`0.` when hidden) and redraws the toast column if it moved.
pub(crate) fn set_top_extra(extra: f32, layer: Option<&WeakEntity<Layer>>, cx: &mut gpui::App) {
    let bits = extra.max(0.).round().to_bits();
    if TOP_EXTRA.swap(bits, Ordering::Relaxed) != bits {
        redraw(layer, cx);
    }
}

/// The column of toasts, over every page and dialog.
pub(crate) struct Layer;

impl Render for Layer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().downgrade();
        // Under the title bar, the header and any active status strip, so it never covers the
        // window's buttons, search, the account or a job's Stop button.
        let extra = f32::from_bits(TOP_EXTRA.load(Ordering::Relaxed));
        let top = crate::titlebar::HEIGHT + crate::tokens::FRAME_INSET + 8. + extra;
        div().size_full().children(toast_stack(top, Some(me)))
    }
}

/// Draws the column again: a card was said, held, let go or clicked away.
pub(crate) fn redraw(layer: Option<&WeakEntity<Layer>>, cx: &mut gpui::App) {
    if let Some(layer) = layer.and_then(WeakEntity::upgrade) {
        layer.update(cx, |_, cx| cx.notify());
    }
}
