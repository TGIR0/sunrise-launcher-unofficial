//! The tab row's room: the tabs on the left, the tab's actions on the right. When the actions'
//! labels would run past the panel, they turn into icon buttons that keep the label as their
//! tooltip; below that, the tabs themselves scroll sideways rather than overlap.
use super::*;

#[cfg(test)]
mod tests;

/// How wide a character of a tab label is (measured on the drawn tabs: 7.5 px), and of a button
/// label: an estimate, since the labels are laid out after the choice is made.
const TAB_CHAR: f32 = 7.5;
const CHAR: f32 = 8.5;
/// The gap between tabs (`widgets::nav::tabs`), and the padding inside one.
const TAB_GAP: f32 = 28.;
const TAB_PAD: f32 = 0.;
/// A button with a label: its side padding and border, the icon and the gap after it.
const BUTTON_FRAME: f32 = 2. * 14. + 2. + 18. + 8.;
/// The gap between the actions, and between the tabs and the actions.
const ACTION_GAP: f32 = 8.;
const ROW_GAP: f32 = 10.;
/// Left over on purpose: the label widths are estimates, and a label that reads wider in another
/// language must not push the actions out of the panel.
pub(super) const SLACK: f32 = 24.;

thread_local! {
    /// How much wider the tab row was drawn than the window's width reckons it: the frame's own
    /// margins, measured, so the room is exact without trailing a sidebar fold by a frame.
    static ROW_OFFSET: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Records the tab row's drawn width against `reckoned`; a change draws again.
pub(super) fn row_measure(reckoned: f32) -> gpui::Canvas<()> {
    gpui::canvas(
        move |bounds, window, _| {
            let off = (f32::from(bounds.size.width) - reckoned).round();
            if ROW_OFFSET.replace(Some(off)) != Some(off) {
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// An icon button is as wide as a Medium button is tall.
#[cfg(test)]
const ICON_BUTTON: f32 = crate::tokens::CONTROL;

/// About how wide the tabs with these `labels` are.
pub(super) fn tabs_width(labels: &[&str]) -> f32 {
    let text: f32 = labels
        .iter()
        .map(|label| label.chars().count() as f32 * TAB_CHAR + TAB_PAD)
        .sum();
    text + TAB_GAP * labels.len().saturating_sub(1) as f32
}

/// About how wide the actions with these `labels` are, with their labels shown.
pub(super) fn actions_width(labels: &[&str]) -> f32 {
    let buttons: f32 = labels
        .iter()
        .map(|label| label.chars().count() as f32 * CHAR + BUTTON_FRAME)
        .sum();
    buttons + ACTION_GAP * labels.len().saturating_sub(1) as f32
}

/// Whether the actions with `labels` must be icons to stand beside the tabs of `tab_labels` in
/// `room` px: the tabs get what they need first.
pub(super) fn needs_icons(room: f32, tab_labels: &[&str], labels: &[&str]) -> bool {
    if labels.is_empty() {
        return false;
    }
    tabs_width(tab_labels) + ROW_GAP + actions_width(labels) + SLACK > room
}

/// What the actions of a tab are called, for working out whether they fit.
pub(super) fn action_labels(tab: Tab) -> Vec<&'static str> {
    match tab {
        Tab::Mods | Tab::Packs | Tab::Shaders => vec![tr("Install"), tr("Add file")],
        Tab::Servers => vec![tr("Host a server"), tr("Add server")],
        Tab::Worlds => vec![tr("Add world")],
        Tab::Logs => Vec::new(),
    }
}

pub(crate) use crate::widgets::button::tab_action as action;

impl Launcher {
    /// The tab row's width as the window and the sidebar (this frame's, as it folds) reckon it.
    pub(super) fn tab_row_reckoned(&self, inset: f32) -> f32 {
        let edges = 2. * crate::tokens::FRAME_INSET + 12.;
        self.window_width - edges - crate::rail::rail_width(self.rail_open()) - 2. - 2. * inset
    }

    /// The tab row's width: reckoned, corrected by what the last frame measured.
    pub(super) fn tab_row_room(&self, inset: f32) -> f32 {
        self.tab_row_reckoned(inset) + ROW_OFFSET.get().unwrap_or(0.)
    }

    /// Whether the actions of `tab` are icon buttons at this window size.
    pub(super) fn actions_compact(&self, tab: Tab, inset: f32) -> bool {
        let tabs: Vec<&str> = Tab::ALL.iter().map(|tab| tab.label()).collect();
        needs_icons(self.tab_row_room(inset), &tabs, &action_labels(tab))
    }
}
