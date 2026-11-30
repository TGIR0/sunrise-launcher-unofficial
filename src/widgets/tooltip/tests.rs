use super::*;

#[test]
fn a_page_tooltip_waits_under_a_layer_and_a_layers_own_always_shows() {
    tips_page(false);
    assert!(tip_shows(true));
    tips_page(true);
    assert!(!tip_shows(true), "the page is covered");
    tips_layers();
    assert!(tip_shows(false), "a menu's own tooltip");
    tips_page(false);
    assert!(tip_shows(true), "uncovered again");
}
