use super::*;

const TABS: [&str; 6] = ["Worlds", "Mods", "Packs", "Shaders", "Servers", "Logs"];

#[test]
fn labels_stay_while_there_is_room_and_go_when_there_is_not() {
    let actions = ["Install", "Add file"];
    let needed = tabs_width(&TABS) + ROW_GAP + actions_width(&actions) + SLACK;
    assert!(!needs_icons(needed + 1., &TABS, &actions));
    assert!(needs_icons(needed - 1., &TABS, &actions));
}

#[test]
fn a_tab_with_no_actions_never_needs_icons() {
    assert!(!needs_icons(10., &TABS, &[]));
}

#[test]
fn a_wide_row_keeps_labels_and_a_narrow_one_does_not() {
    // Window 1250, sidebar open (232 + insets), page insets 24 each: about 930 px of row.
    let servers = ["Host a server", "Add server"];
    assert!(!needs_icons(1100., &TABS, &servers));
    assert!(needs_icons(700., &TABS, &servers));
}

#[test]
fn icon_buttons_take_less_than_labelled_ones() {
    let actions = ["Install", "Add file"];
    assert!(2. * ICON_BUTTON + ACTION_GAP < actions_width(&actions));
}
