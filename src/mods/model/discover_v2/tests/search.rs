//! Discover's sorting and the filter column's counts.
use super::*;

#[test]
fn category_counts_ignore_the_category_pick_and_follow_fit_and_search() {
    let build = "26.3-0.1.0";
    let release = |c| vec![make_release("1.0.0", "2026-11-22", build, &[build], &[], c)];
    let other = vec![make_release(
        "1.0.0",
        "2026-11-22",
        build,
        &[],
        &[build],
        '3',
    )];
    let index = sample_index(
        vec![
            make_project(
                "Aa11Bb22",
                "wayfinder",
                "Wayfinder",
                "Minimap",
                &["utility"],
                release('1'),
            ),
            make_project(
                "Cc33Dd44",
                "lamps",
                "Lamps",
                "Light blocks",
                &["decoration", "utility"],
                release('2'),
            ),
            make_project(
                "Ee55Ff66",
                "old",
                "Old Lamps",
                "Light blocks",
                &["decoration"],
                other,
            ),
        ],
        Vec::new(),
    );
    let list = cards(&index, Some(build), &label_build, &LocalFits::default());
    let cats = vec!["utility".to_owned(), "decoration".to_owned()];
    let picked = V2Filters {
        category: Some("utility".to_owned()),
        ..V2Filters::default()
    };
    let counts = category_counts(&list, &cats, &picked);
    assert_eq!(
        counts,
        vec![("utility".to_owned(), 2), ("decoration".to_owned(), 1)]
    );
    let all = V2Filters {
        show_all: true,
        ..V2Filters::default()
    };
    assert_eq!(category_counts(&list, &cats, &all)[1].1, 2);
    let lamps = V2Filters {
        text: "lamps".to_owned(),
        ..V2Filters::default()
    };
    assert_eq!(category_counts(&list, &cats, &lamps)[0].1, 1);
}

#[test]
fn most_downloaded_puts_unknown_counts_last_and_ties_by_name() {
    let build = "26.3-0.1.0";
    let project = |id: &str, name: &str, downloads: Option<u64>, sha: char| Project {
        downloads,
        ..make_project(
            id,
            &name.to_lowercase(),
            name,
            "A mod",
            &["utility"],
            vec![make_release(
                "1.0.0",
                "2026-11-20",
                build,
                &[build],
                &[],
                sha,
            )],
        )
    };
    let index = sample_index(
        vec![
            project("Aa11Bb22", "Unknown", None, '1'),
            project("Cc33Dd44", "Popular", Some(12_300), '2'),
            project("Ee55Ff66", "Beta", Some(40), '3'),
            project("Gg77Hh88", "Alpha", Some(40), '4'),
        ],
        Vec::new(),
    );
    let list = cards(&index, Some(build), &label_build, &LocalFits::default());
    let shown = discover(
        &list,
        &V2Filters {
            sort: V2Sort::Downloads,
            ..V2Filters::default()
        },
    );
    let names: Vec<&str> = shown.iter().map(|&i| list[i].name.as_str()).collect();
    assert_eq!(names, ["Popular", "Alpha", "Beta", "Unknown"]);
    assert_eq!(list[shown[0]].downloads, Some(12_300));
}
