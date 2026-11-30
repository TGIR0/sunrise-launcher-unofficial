#[test]
fn links_are_shown_as_typed() {
    assert_eq!(
        super::short_link("https://www.microsoft.com/link"),
        "microsoft.com/link"
    );
    assert_eq!(
        super::short_link("https://login.live.com/oauth20_remoteconnect.srf"),
        "login.live.com/oauth20_remoteconnect.srf"
    );
}

#[test]
fn eight_letter_codes_read_as_two_groups_of_four() {
    assert_eq!(super::code::groups("5BDV5F5P"), ["5BDV", "5F5P"]);
    // Any other code is shown as Microsoft sent it.
    assert_eq!(super::code::groups("ABCD-EFGH"), ["ABCD-EFGH"]);
    assert_eq!(super::code::groups("ABC123"), ["ABC123"]);
}
