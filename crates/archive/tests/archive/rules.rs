use archive::{
    Character, Collection, MAX_NAME_LENGTH, MAX_PORTRAITS, automatic_character_name,
    note_tag_ranges, note_tags, parse_color, shorten, text_length, unique_collection_name,
};

fn collections(names: &[&str]) -> Vec<Collection> {
    names.iter().map(|name| Collection::new(*name)).collect()
}

#[test]
fn the_limits_are_known() {
    assert_eq!((MAX_PORTRAITS, MAX_NAME_LENGTH), (5, 120));
}

#[test]
fn a_new_collection_gets_a_free_name() {
    let existing = collections(&["Court", "GUESTS", "Guests (2)"]);
    for (base, expected) in [
        ("Hall", "Hall"),
        ("court", "court (2)"),
        ("Guests", "Guests (3)"),
    ] {
        assert_eq!(unique_collection_name(&existing, base), expected);
    }
    let long = "N".repeat(130);
    let name = unique_collection_name(&existing, &long);
    assert_eq!(name, "N".repeat(120));
    let name = unique_collection_name(&collections(&[&name]), &long);
    assert_eq!(name, format!("{} (2)", "N".repeat(116)));
}

#[test]
fn a_character_without_a_name_gets_a_free_one() {
    let mut court = Collection::new("Court");
    for expected in [
        "Unnamed character",
        "Unnamed character 2",
        "Unnamed character 3",
    ] {
        let name = automatic_character_name(&court);
        assert_eq!(name, expected);
        court
            .characters
            .push(Character::new(&format!(" {} ", name.to_uppercase()), ""));
    }
}

#[test]
fn a_new_character_is_ready_to_be_stored() {
    let before = archive::now();
    let ragnhild = Character::new("  Ragnhild  ", " dna-value\n");
    assert_eq!(
        (ragnhild.name.as_str(), ragnhild.dna.as_str()),
        ("Ragnhild", "dna-value")
    );
    assert!(ragnhild.created >= Some(before) && ragnhild.created == ragnhild.modified);
    assert_ne!(ragnhild.id, Character::new("Ragnhild", "").id);
    assert!(!ragnhild.is_draft() && Character::new("Draft", "  ").is_draft());
    assert_eq!(text_length(&Character::new(&"n".repeat(130), "").name), 120);
}

#[test]
fn the_cover_is_always_an_existing_portrait() {
    let mut character = Character {
        cover_index: 7,
        ..Character::default()
    };
    assert_eq!(character.cover(), 0);
    character.images = vec!["a.png".into(), "b.png".into()];
    assert_eq!(character.cover(), 1);
    character.cover_index = 0;
    assert_eq!(character.cover(), 0);
}

#[test]
fn text_is_measured_in_utf16_but_never_cut_inside_a_character() {
    assert_eq!([text_length("Zoë"), text_length("👑")], [3, 2]);
    assert_eq!(shorten("👑👑", 4), "👑👑");
    assert_eq!(shorten("👑👑", 3), "👑");
    assert_eq!(shorten("👑👑", 1), "");
    assert_eq!(shorten("Zoë", 9), "Zoë");
}

#[test]
fn tags_are_found_in_notes() {
    for (note, expected) in [
        (
            "Mother of #Queens, #queens and\n#kings",
            &["queens", "kings"][..],
        ),
        ("#first,#second #third", &["first", "second", "third"]),
        ("no#tag, ## and # alone", &[]),
        ("#a#b", &["a"]),
        ("(#c) \u{a0}#Zoë!", &["zoë!"]),
        ("", &[]),
    ] {
        assert_eq!(note_tags(note), expected, "{note}");
    }
    let note = "é #One, #two";
    let marked: Vec<&str> = note_tag_ranges(note).map(|range| &note[range]).collect();
    assert_eq!(marked, ["#One", "#two"]);
}

#[test]
fn colors_have_six_digits() {
    assert_eq!(parse_color("#DF966d"), Some([0xdf, 0x96, 0x6d]));
    for invalid in [
        "", "#", "df966d", "#df966", "#df966d0", "#12345g", "#+12345", "#ééé", " #df966d",
    ] {
        assert_eq!(parse_color(invalid), None, "{invalid}");
    }
}
