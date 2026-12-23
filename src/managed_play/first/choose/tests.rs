use super::*;

const PIN: &str = "26.4-0.1.0";
const OTHER: &str = "26.4-0.2.0";

fn release(tag: &str) -> Release {
    Release {
        tag: tag.into(),
        name: format!("Sunrise {tag}"),
        body: String::new(),
        date: String::new(),
        time: String::new(),
        published_at: String::new(),
        asset: Some(("asset".into(), 1)),
        prerelease: false,
        nightly: None,
        target_commitish: None,
        indexed: None,
    }
}

fn no_request(tag: &str) -> Result<Option<Release>, String> {
    panic!("looked up {tag}")
}

#[test]
fn an_installed_or_listed_build_is_chosen_without_a_request() {
    let listed = release(PIN);
    for (pin, target) in [(Some(PIN), Some(PIN)), (Some(PIN), None), (None, Some(PIN))] {
        let installed = choice(pin, target, Some(&listed), |tag| tag == PIN, no_request);
        assert!(matches!(installed, Ok(Some(Choice::Installed(PIN)))));
        let download = choice(pin, target, Some(&listed), |_| false, no_request);
        assert!(matches!(download, Ok(Some(Choice::Listed(found))) if found.tag == PIN));
    }
}

#[test]
fn only_an_unlisted_pin_is_looked_up_and_by_its_exact_tag() {
    for target in [Some(PIN), None] {
        let found = choice(
            Some(PIN),
            target,
            None,
            |_| false,
            |tag| {
                assert_eq!(tag, PIN);
                Ok::<_, String>(Some(release(tag)))
            },
        );
        assert!(matches!(found, Ok(Some(Choice::Unlisted(found))) if found.tag == PIN));
        let unpublished = choice(
            Some(PIN),
            target,
            None,
            |_| false,
            |_| Ok::<_, String>(None),
        );
        assert!(matches!(unpublished, Ok(None)));
        let offline = choice(Some(PIN), target, None, |_| false, |_| Err("offline"));
        assert!(matches!(offline, Err("offline")));
    }
    // A profile that follows its channel, or one committed to another build, asks for nothing.
    for (pin, target) in [(None, None), (None, Some(PIN)), (Some(PIN), Some(OTHER))] {
        let none = choice(pin, target, None, |_| false, no_request);
        assert!(matches!(none, Ok(None)), "{pin:?} {target:?}");
    }
}
