//! Finding, sorting, filtering, looking at and arranging characters.

use archive::SortMode;
use rune::Key;

use super::*;
use crate::gallery::{ComparisonTab, View};

#[test]
fn the_newest_change_comes_first_and_other_orders_can_be_chosen() {
    let mut test = Test::open(&court());
    assert_eq!(test.names(), ["Astrid", "Zoe", "Matilda"]);
    test.click("sort-button");
    test.click("sort-Name A-Z");
    assert_eq!(test.names(), ["Astrid", "Matilda", "Zoe"]);
    test.until("the order is saved", |s| {
        s.collections[0].sort_mode == Some(SortMode::Name)
    });
    test.click("sort-button");
    test.click("sort-Oldest first");
    assert_eq!(test.names(), ["Matilda", "Zoe", "Astrid"]);
    test.click("sort-button");
    test.click("sort-Custom");
    assert_eq!(test.names(), ["Zoe", "Astrid", "Matilda"]);
}

#[test]
fn a_collection_remembers_its_order() {
    let mut test = Test::open(&court());
    test.click("sort-button");
    test.click("sort-Name A-Z");
    test.click("collection-Wessex");
    assert_eq!(test.s().sort, SortMode::Recent);
    test.click("collection-Court");
    assert_eq!(test.s().sort, SortMode::Name);
    test.until("the order is on the disk", |_| true);
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].sort_mode, Some(SortMode::Name));
}

#[test]
fn the_search_looks_at_names_titles_and_tags() {
    let mut test = Test::open(&court());
    test.ctrl('f');
    test.write("norway");
    assert_eq!(test.names(), ["Astrid"]);
    for query in ["RULER", "tag:norse, ruler"] {
        test.ctrl('a');
        test.write(query);
        assert_eq!(test.names(), ["Astrid"], "{query}");
    }
    test.ctrl('a');
    test.write("tags: rul");
    assert_eq!(test.names(), [""; 0]);
    test.click("clear-search");
    assert_eq!(test.names().len(), 3);
}

#[test]
fn filters_add_up_and_can_be_cleared() {
    let mut test = Test::open(&court());
    test.click("filter-button");
    test.click("dna-No DNA");
    assert_eq!(test.names(), ["Matilda"]);
    test.click("dna-All");
    test.click("tag-norse");
    test.click("only-favorites");
    assert_eq!(test.names(), [""; 0]);
    assert_eq!(test.s().filters.count(), 2);
    test.click("clear-filters");
    assert_eq!(test.names().len(), 3);
    test.press(Key::Escape);
    assert!(!test.shows("popup"));
}

#[test]
fn all_characters_are_shown_across_collections() {
    let mut test = Test::open(&court());
    test.click("nav-all");
    assert_eq!(test.names(), ["Edith", "Astrid", "Zoe", "Matilda"]);
    test.click("sort-button");
    assert!(
        !test.shows("sort-Custom"),
        "there is no order of one's own across collections"
    );
    test.press(Key::Escape);
    test.click("start-picking");
    assert!(
        test.s().picked.is_none(),
        "several can only be chosen within a collection"
    );

    /* Quick Look follows the character into the collection that owns it. */
    test.click("card-e");
    assert_eq!(test.s().open, "Wessex");
    test.press(Key::Right);
    assert_eq!(test.s().selected.as_deref(), Some("a"));
    assert_eq!(test.s().open, "Court");
    assert!(test.s().all);
}

#[test]
fn quick_look_steps_through_what_is_visible_and_closes() {
    let mut test = Test::open(&court());
    test.click("card-a");
    assert!(test.shows("quick-look"));
    test.press(Key::Left);
    assert_eq!(
        test.s().selected.as_deref(),
        Some("a"),
        "there is nothing before the first"
    );
    test.click("next-character");
    test.press(Key::Right);
    assert_eq!(test.s().selected.as_deref(), Some("m"));
    test.press(Key::Right);
    assert_eq!(
        test.s().selected.as_deref(),
        Some("m"),
        "there is nothing after the last"
    );
    test.press(Key::Escape);
    assert_eq!(test.s().selected, None);
    assert!(!test.shows("quick-look"));
}

#[test]
fn favorites_are_kept_with_the_gallery() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.click("quick-favorite");
    test.press(Key::Escape);
    test.click("nav-favorites");
    assert_eq!(test.names(), ["Astrid"]);
    let settings = archive::Settings::load(&test.s().data_dir, None).unwrap();
    assert_eq!(settings.favorites, ["a"]);
}

#[test]
fn every_view_shows_the_same_characters() {
    let mut test = Test::open(&court());
    for (button, view) in [
        ("Compact grid", View::Compact),
        ("Compact list", View::Table),
    ] {
        test.click(button);
        assert_eq!(test.s().view, view);
        for card in ["card-a", "card-z", "card-m"] {
            assert!(
                test.shows(card),
                "{button} shows no {card}: {:?}",
                test.rt.find("rows")
            );
        }
    }
    test.menu("View", "Comfortable grid");
    assert_eq!(test.s().view, View::Cards);
}

#[test]
fn a_large_archive_only_builds_the_cards_in_sight() {
    let many = (0..3000).map(|n| character(&format!("c{n}"), &format!("Name {n}"), 5000 - n));
    let mut test = Test::open(&[collection("Many", many.collect())]);
    assert!(test.shows("card-c0"));
    assert!(!test.shows("card-c200"));
    test.click("card-c0");
    for _ in 0..40 {
        test.press(Key::Right);
    }
    assert_eq!(test.s().selected.as_deref(), Some("c40"));
    test.press(Key::Escape);
    assert!(test.shows("card-c40"), "the page follows Quick Look");
}

#[test]
fn up_to_four_characters_can_be_compared() {
    let five = (0..5).map(|n| character(&format!("c{n}"), &format!("Name {n}"), 100 - n));
    let mut test = Test::open(&[collection("Five", five.collect())]);
    let compare = |test: &mut Test, id: &str| {
        test.right_click(&format!("card-{id}"));
        test.click("context-compare");
    };
    compare(&mut test, "c0");
    assert!(test.shows("compare-bar") && !test.s().comparison.expanded);
    compare(&mut test, "c1");
    assert!(test.shows("compare"), "the second one opens the comparison");
    test.click("compare-zoom-in");
    assert_eq!(test.s().comparison.zoom, 1.25);
    test.click("compare-tab-DNA differences");
    assert_eq!(test.s().comparison.tab, ComparisonTab::Dna);
    test.click("compare-collapse");
    test.click("compare-expand");
    test.press(Key::Escape);
    assert!(!test.s().comparison.expanded);
    compare(&mut test, "c2");
    compare(&mut test, "c3");
    assert!(
        !test.s().comparison.expanded,
        "a closed comparison stays closed"
    );
    compare(&mut test, "c4");
    test.says("limited to four");
    assert_eq!(test.s().comparison.ids.len(), 4);
    compare(&mut test, "c0");
    assert_eq!(test.s().comparison.ids, ["c1", "c2", "c3"]);
    test.click("compare-clear");
    assert!(!test.shows("compare-bar"));
}

/// Presses on one element, moves in steps to a place on another and lets go.
fn drag(test: &mut Test, from: &str, to: &str, x: f32, y: f32) {
    let (start_x, start_y) = test.rt.find(from).unwrap();
    test.rt.pointer_move(start_x, start_y);
    test.rt.pointer_down(start_x, start_y);
    for step in 1..=12 {
        let [left, top, width, height] = test.rt.presented(to).unwrap().0;
        let (end_x, end_y) = (left + width * x, top + height * y);
        let part = step as f32 / 12.0;
        test.rt.pointer_move(
            start_x + (end_x - start_x) * part,
            start_y + (end_y - start_y) * part,
        );
        test.frames();
    }
    let [left, top, width, height] = test.rt.presented(to).unwrap().0;
    test.rt.pointer_up(left + width * x, top + height * y);
    test.frames();
}

#[test]
fn cards_can_be_dragged_into_an_order_of_ones_own() {
    let mut test = Test::open(&court());
    assert_eq!(test.names(), ["Astrid", "Zoe", "Matilda"]);
    drag(&mut test, "card-a", "card-m", 0.8, 0.5);
    test.says("Custom order saved.");
    assert_eq!(test.names(), ["Zoe", "Matilda", "Astrid"]);
    let saved = test.saved();
    assert_eq!(saved[0].sort_mode, Some(SortMode::Custom));
    assert_eq!(saved[0].characters[2].name, "Astrid");
}

#[test]
fn a_card_dropped_during_a_search_leaves_the_hidden_ones_in_place() {
    let six = ["Ada", "Hidden 1", "Alma", "Hidden 2", "Anna", "Hidden 3"];
    let six = six
        .iter()
        .enumerate()
        .map(|(n, name)| character(&format!("c{n}"), name, 1));
    let mut start = vec![collection("Six", six.collect())];
    start[0].sort_mode = Some(SortMode::Custom);
    let mut test = Test::open(&start);
    test.ctrl('f');
    test.write("a");
    assert_eq!(test.names(), ["Ada", "Alma", "Anna"]);
    drag(&mut test, "card-c4", "card-c0", 0.2, 0.5);
    test.says("Custom order saved.");
    let names: Vec<String> = test.saved()[0]
        .characters
        .iter()
        .map(|c| c.name.clone())
        .collect();
    assert_eq!(
        names,
        ["Anna", "Hidden 1", "Ada", "Hidden 2", "Alma", "Hidden 3"]
    );
}

#[test]
fn a_card_dropped_where_it_was_changes_nothing() {
    let mut test = Test::open(&court());
    drag(&mut test, "card-z", "card-z", 0.6, 0.6);
    assert_eq!(test.names(), ["Astrid", "Zoe", "Matilda"]);
    assert_eq!(test.s().sort, SortMode::Recent);
    assert!(test.s().reorder.is_none());
}

#[test]
fn collections_can_be_dragged_even_during_a_search() {
    let names = ["Alba", "Hidden 1", "Alsace", "Hidden 2", "Altai"];
    let start: Vec<Collection> = names.iter().map(|name| Collection::new(*name)).collect();
    let mut start = start;
    start[0].characters.push(character("a", "Astrid", 1));
    let mut test = Test::open(&start);
    test.click("collection-search");
    test.write("al");
    assert!(!test.shows("collection-Hidden 1"));
    drag(&mut test, "collection-Altai", "collection-Alba", 0.5, 0.2);
    test.says("Collection order saved.");
    let saved: Vec<String> = test.saved().into_iter().map(|c| c.name).collect();
    assert_eq!(saved, ["Altai", "Alba", "Hidden 1", "Alsace", "Hidden 2"]);
}

#[test]
fn the_licenses_of_others_can_be_read() {
    let mut test = Test::open(&court());
    test.menu("Help", "Licenses");
    assert!(test.shows("licenses"));
    test.press(Key::Escape);
    assert!(!test.shows("licenses"));
}

#[test]
fn an_open_comparison_has_the_keyboard() {
    let mut test = Test::open(&court());
    let compare = |test: &mut Test, id: &str| {
        test.right_click(&format!("card-{id}"));
        test.click("context-compare");
    };
    compare(&mut test, "a");
    compare(&mut test, "z");
    test.press(Key::Escape);
    assert!(!test.s().comparison.expanded);
    compare(&mut test, "m");
    test.click("compare-expand");
    test.click("collection-Court");
    test.click("compare-tab-DNA differences");
    test.press(Key::Delete);
    assert!(
        test.s().dialog.is_none(),
        "this is not about the collection"
    );
    test.click("compare-remove-a");
    test.press(Key::Escape);
    assert!(!test.s().comparison.expanded);
    assert_eq!(test.s().comparison.ids, ["z", "m"]);
}

#[test]
fn an_order_is_chosen_with_the_arrow_keys() {
    let mut test = Test::open(&court());
    test.click("sort-button");
    test.press(Key::Down);
    test.press(Key::Down);
    test.press(Key::Enter);
    assert_eq!(test.s().sort, SortMode::Name);
    test.press(Key::Enter);
    assert!(test.shows("popup"), "the button has the keyboard again");
    test.press(Key::End);
    test.press(Key::Escape);
    assert!(!test.shows("popup"));
    assert_eq!(test.s().sort, SortMode::Name);
}

#[test]
fn quick_look_makes_way_for_the_search_and_closes_menus() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("menu-File");
    assert!(test.shows("popup"));
    test.click("quick-tab-Notes");
    assert!(!test.shows("popup") && test.shows("quick-look"));
    test.ctrl('f');
    test.write("ast");
    assert_eq!(test.names(), ["Astrid"]);
    assert!(!test.shows("quick-look"));
}
