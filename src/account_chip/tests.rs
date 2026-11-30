use super::*;

fn account(uuid: &str, name: &str) -> account::Account {
    account::Account {
        uuid: uuid.into(),
        name: name.into(),
        skin: None,
        cape: None,
    }
}

fn three(selected: Option<&str>) -> Accounts {
    Accounts {
        accounts: vec![
            account("a1", "Juniper"),
            account("b2", "Mossbyte"),
            account("c3", "Cinder"),
        ],
        selected: selected.map(Into::into),
    }
}

#[test]
fn every_account_is_listed_and_only_the_one_that_plays_is_ticked() {
    let none = std::collections::HashMap::new();
    let listed = rows(&three(Some("b2")), &none);
    let names: Vec<_> = listed.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Juniper", "Mossbyte", "Cinder"]);
    let ticked: Vec<_> = listed.iter().map(|r| r.plays).collect();
    assert_eq!(ticked, [false, true, false]);
    assert!(listed.iter().all(|r| !r.signed_out));
}

#[test]
fn the_tick_follows_a_switch_and_nobody_is_ticked_when_nobody_is_picked() {
    let none = std::collections::HashMap::new();
    let mut accounts = three(Some("a1"));
    accounts.play_as("c3").unwrap();
    let listed = rows(&accounts, &none);
    assert_eq!(
        listed.iter().position(|r| r.plays),
        Some(2),
        "the row switched to"
    );
    assert_eq!(listed.iter().filter(|r| r.plays).count(), 1);
    assert!(rows(&three(None), &none).iter().all(|r| !r.plays));
}

#[test]
fn signed_out_accounts_are_flagged_in_the_menu() {
    let mut status = std::collections::HashMap::new();
    status.insert(
        "a1".into(),
        account::session::Status {
            state: account::session::State::SignInRequired,
            expires_at: None,
            message: "Sign in again in your browser.".into(),
        },
    );
    status.insert(
        "b2".into(),
        account::session::Status {
            state: account::session::State::Ready,
            expires_at: None,
            message: "Ready".into(),
        },
    );
    let listed = rows(&three(Some("b2")), &status);
    let flags: Vec<_> = listed.iter().map(|r| r.signed_out).collect();
    assert_eq!(flags, [true, false, false]);
}

#[test]
fn adding_keeps_the_menu_and_every_other_action_closes_it() {
    assert_eq!(sheet_after(&Action::Add), Some(Sheet::AccountMenu));
    for closes in [
        Action::PlayAs("a1".into()),
        Action::Manage,
        Action::Settings,
        Action::SignInAgain("a1".into()),
        Action::CopyUuid("a1".into()),
        Action::ManageSkin("a1".into()),
        Action::Remove("a1".into()),
        Action::MoveUp("a1".into()),
        Action::MoveDown("a1".into()),
    ] {
        assert_eq!(sheet_after(&closes), None, "{closes:?}");
    }
}

#[test]
fn the_menu_is_back_when_the_sign_in_it_started_ends() {
    let open = sheet_after(&Action::Add);
    assert!(!shows(open, true), "the sign-in is in front");
    // Done, refused or cancelled: the sign-in screen closes and nothing else changed.
    assert!(shows(open, false));
    assert!(!shows(None, false));
    assert!(!shows(Some(Sheet::Build), false));
}

#[test]
fn the_sign_in_opened_to_add_an_account_is_titled_so() {
    assert_eq!(sign_in_title(false, 3, false), "Add a Microsoft account");
    // Nobody signed in yet, or one account signing in again.
    assert_eq!(sign_in_title(false, 0, false), "Sign in to play");
    assert_eq!(sign_in_title(true, 3, false), "Sign in to play");
    // Opened by an install, it says so; adding an account beside others still says that.
    assert_eq!(sign_in_title(false, 0, true), "Sign in to install");
    assert_eq!(sign_in_title(true, 1, true), "Sign in to install");
    assert_eq!(sign_in_title(false, 2, true), "Add a Microsoft account");
}

#[test]
fn the_menu_hangs_under_the_chip_and_stays_inside_the_window() {
    let chip = Bounds::new(
        gpui::point(px(1082.), px(20.)),
        gpui::size(px(172.), px(44.)),
    );
    assert_eq!(place(Some(chip), 1280.), (70., 26.));
    // A chip against the window's edge: the menu keeps its margin.
    let flush = Bounds::new(gpui::point(px(628.), px(0.)), gpui::size(px(172.), px(44.)));
    assert_eq!(place(Some(flush), 800.), (50., EDGE));
    assert_eq!(
        place(None, 800.),
        (tokens::FRAME_INSET + tokens::HEADER + GAP, EDGE)
    );
}

/// #709: GPUI can deliver the next row's enter before the old row's leave. The delayed leave of
/// the old row must not close the new row's submenu.
#[test]
fn entering_the_next_row_before_the_old_row_leaves_keeps_its_submenu() {
    let mut menu = Menu::default();
    menu.hover_row("a1");
    assert!(menu.hover_row("b2"));
    assert_eq!(menu.unhover_row("a1"), None);
    assert_eq!(menu.sub.as_deref(), Some("b2"));
}

/// A close timer is cancelled by hovering again, even within the delay.
#[test]
fn a_close_timer_does_not_close_a_submenu_hovered_again() {
    let mut menu = Menu::default();
    menu.hover_row("a1");
    let leaves = menu.unhover_row("a1").expect("a close may be scheduled");
    menu.hover_row("a1");
    assert!(!menu.close_if_still_left(leaves));
    assert_eq!(menu.sub.as_deref(), Some("a1"));
}

/// The timer closes the submenu when the pointer really stayed away.
#[test]
fn the_timer_closes_the_submenu_when_the_pointer_stayed_away() {
    let mut menu = Menu::default();
    menu.hover_row("a1");
    let leaves = menu.unhover_row("a1").expect("a close may be scheduled");
    assert!(menu.close_if_still_left(leaves));
    assert_eq!(menu.sub, None);
}

/// Moving from the row onto its submenu keeps it open; leaving the submenu then schedules the
/// close like leaving the row does.
#[test]
fn resting_on_the_submenu_keeps_it_open_when_the_row_loses_the_pointer() {
    let mut menu = Menu::default();
    menu.hover_row("a1");
    menu.hover_submenu("a1");
    assert_eq!(menu.unhover_row("a1"), None);
    assert!(menu.unhover_submenu("a1").is_some());
    assert_eq!(menu.sub.as_deref(), Some("a1"));
}

/// Hovering a row that has no submenu closes the open one at once, with no delay.
#[test]
fn a_row_with_no_submenu_closes_the_open_one_at_once() {
    let mut menu = Menu::default();
    menu.hover_row("a1");
    assert!(menu.close_now());
    assert_eq!(menu.sub, None);
    assert!(!menu.close_now());
}
