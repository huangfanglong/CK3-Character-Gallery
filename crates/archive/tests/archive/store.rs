use std::collections::HashSet;
use std::fs::{self, File};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use archive::{Character, Collection, Opened, Saved, SortMode, open, save};
use serde_json::{Value, json};

use crate::{TestFolder, names_in, read_json};

fn open_json(data_dir: &Path, content: &Value) -> Opened {
    open_text(data_dir, content.to_string())
}

fn open_text(data_dir: &Path, content: impl AsRef<[u8]>) -> Opened {
    fs::write(data_dir.join("galleries.json"), content).unwrap();
    open(data_dir).unwrap()
}

fn character(id: &str, name: &str) -> Character {
    Character {
        id: id.into(),
        name: name.into(),
        ..Character::default()
    }
}

fn names(opened: &Opened) -> Vec<&str> {
    opened
        .collections
        .iter()
        .map(|collection| collection.name.as_str())
        .collect()
}

/// Opens a file like a program that lets others at most read it.
fn hold(path: &Path, others_may_read: bool) -> File {
    let share = u32::from(others_may_read);
    File::options()
        .read(true)
        .share_mode(share)
        .open(path)
        .unwrap()
}

/// How many recovery copies there are.
fn copies(data_dir: &Path) -> usize {
    let names = names_in(data_dir).into_iter();
    names
        .filter(|name| name.contains(".corrupt-") && !name.ends_with(".txt"))
        .count()
}

fn recovery_name(opened: &Opened) -> String {
    let file = opened.recovery_file.as_ref().unwrap();
    file.file_name().unwrap().to_str().unwrap().to_owned()
}

#[test]
fn a_new_archive_has_one_empty_collection() {
    let folder = TestFolder::new();
    let data_dir = folder.join("data");
    let opened = open(&data_dir).unwrap();
    assert_eq!(opened.collections, [Collection::new("Default")]);
    assert_eq!((opened.warning, opened.recovery_file), (None, None));
    assert_eq!(names_in(&data_dir), ["galleries.json", "images"]);
    assert_eq!(
        fs::read_to_string(data_dir.join("galleries.json")).unwrap(),
        "[\n  {\n    \"name\": \"Default\",\n    \"characters\": []\n  }\n]"
    );
}

#[test]
fn an_unreadable_archive_becomes_a_recovery_copy() {
    for content in [
        "{ broken archive",
        r#"{"invalid":true}"#,
        r#"[{"name":"Default","records":[]}]"#,
    ] {
        let folder = TestFolder::new();
        let opened = open_text(&folder, content);
        assert_eq!(opened.collections, [Collection::new("Default")]);
        let name = recovery_name(&opened);
        assert_eq!(
            opened.warning.unwrap(),
            format!("The archive was unreadable. A recovery copy was saved as {name}.")
        );
        assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), content);
        assert_eq!(
            read_json(&folder.join("galleries.json")),
            json!([{ "name": "Default", "characters": [] }])
        );
    }
}

#[test]
fn an_unreadable_archive_stays_if_it_cannot_be_replaced() {
    let folder = TestFolder::new();
    fs::write(folder.join("galleries.json"), "{ broken").unwrap();
    fs::create_dir(folder.join("galleries.json.tmp")).unwrap();
    assert!(open(&folder).is_err());
    fs::remove_dir(folder.join("galleries.json.tmp")).unwrap();

    // There is an archive at every moment, even if the new one never comes.
    let held = hold(&folder.join("galleries.json"), true);
    assert!(open(&folder).is_err());
    drop(held);
    assert_eq!(names_in(&folder), ["galleries.json", "images"]);
    let content = fs::read_to_string(folder.join("galleries.json"));
    assert_eq!(content.unwrap(), "{ broken");
    assert!(
        open(&folder).unwrap().warning.is_some(),
        "The user still reads about it."
    );
}

#[test]
fn an_empty_list_gets_a_collection_for_the_first_character() {
    let folder = TestFolder::new();
    let opened = open_text(&folder, "[]");
    assert_eq!(opened.collections, [Collection::new("Default")]);
    assert_eq!(opened.warning, None);
}

#[test]
fn damaged_entries_do_not_hide_the_intact_ones() {
    let folder = TestFolder::new();
    let damaged = json!([
        { "name": "Court", "theme": "kept too", "characters": [
            { "id": "intact", "name": "Kept", "dna": "dna", "images": [] },
            { "id": "nameless" },
            null,
            { "id": "", "name": "No id" },
            { "id": "number", "name": "DNA is no text", "dna": 5 },
            { "id": "draft", "name": "No DNA", "dna": null },
        ] },
        { "name": "No records" },
        { "name": "Empty", "characters": [] },
    ]);
    let opened = open_json(&folder, &damaged);
    let mut court = Collection::new("Court");
    court.extra.insert("theme".into(), "kept too".into());
    court.characters = vec![
        Character {
            dna: "dna".into(),
            ..character("intact", "Kept")
        },
        character("draft", "No DNA"),
    ];
    let usable = [court, Collection::new("Empty")];
    assert_eq!(opened.collections, usable);
    let name = recovery_name(&opened);
    assert_eq!(
        opened.warning.unwrap(),
        format!(
            "5 damaged entries could not be loaded. A recovery copy of the original archive was saved as {name}."
        )
    );
    assert_eq!(
        read_json(&folder.join(name)),
        damaged,
        "The recovery copy is the original."
    );

    let reopened = open(&folder).unwrap();
    assert_eq!(reopened.collections, usable);
    assert_eq!(
        (reopened.warning, reopened.recovery_file),
        (None, None),
        "The user reads it once."
    );
}

#[test]
fn a_damaged_value_does_not_cost_the_record() {
    let folder = TestFolder::new();
    let object = json!({ "unexpected": true });
    let original = json!([{ "name": "Court", "characters": [
        { "id": "objects", "name": "Objects", "dna": "kept", "title": object, "note": object,
          "created": object, "modified": [], "coverIndex": object, "tags": "king", "images": "portrait.png" },
        { "id": "tags", "name": "Tags", "tags": ["king", 1066, null, object] },
        { "id": "portraits", "name": "Portraits", "images": [null, "a.png", 5, "", "b.png", object], "coverIndex": 4 },
        { "id": "intact", "name": "Intact" },
    ] }]);
    let opened = open_json(&folder, &original);
    assert_eq!(
        opened.collections[0].characters,
        [
            Character {
                dna: "kept".into(),
                ..character("objects", "Objects")
            },
            Character {
                tags: vec!["king".into(), "1066".into()],
                ..character("tags", "Tags")
            },
            Character {
                images: vec!["a.png".into(), "b.png".into()],
                cover_index: 1,
                ..character("portraits", "Portraits")
            },
            character("intact", "Intact"),
        ],
        "The cover is still the same portrait."
    );
    let name = recovery_name(&opened);
    assert_eq!(
        opened.warning.unwrap(),
        format!(
            "3 characters were loaded without their damaged values. A recovery copy of the original archive was saved as {name}."
        ),
        "Every character was loaded, so no entry is lost."
    );
    assert_eq!(read_json(&folder.join(name)), original);
}

#[test]
fn plain_values_of_another_type_are_converted_or_kept() {
    let folder = TestFolder::new();
    let opened = open_json(
        &folder,
        &json!([{ "name": "Court", "sortMode": "by heart", "characters": [{
            "id": "odd", "name": "Odd", "title": 1066, "note": null, "created": "once", "modified": true,
            "coverIndex": "1", "images": ["a.png", "b.png"], "nameColor": "red", "titleColor": "#DF966D",
        }] }]),
    );
    assert_eq!(
        (opened.warning, opened.recovery_file),
        (None, None),
        "Nothing is lost."
    );
    let odd = &opened.collections[0].characters[0];
    assert_eq!(
        (odd.title.as_str(), odd.note.as_str(), odd.cover_index),
        ("1066", "", 1)
    );
    assert_eq!(
        (odd.created, odd.modified, odd.name_color),
        (None, None, None)
    );
    assert_eq!(odd.title_color, Some([0xdf, 0x96, 0x6d]));
    assert_eq!(opened.collections[0].sort_mode, None);

    save(&folder, &opened.collections).unwrap();
    let saved = read_json(&folder.join("galleries.json"));
    assert_eq!(saved[0]["sortMode"], "by heart");
    let saved = &saved[0]["characters"][0];
    assert_eq!(
        [
            &saved["created"],
            &saved["modified"],
            &saved["nameColor"],
            &saved["titleColor"]
        ],
        [
            &json!("once"),
            &json!(true),
            &json!("red"),
            &json!("#df966d")
        ],
        "What cannot be converted stays in the file."
    );
}

#[test]
fn a_file_of_version_4_keeps_everything_but_derived_values() {
    let folder = TestFolder::new();
    let written_by_version_4 = json!([{
        "name": "Court of Tunis",
        "characters": [{
            "id": "517ee730-eba6-48c7-8542-3725dab9f37c",
            "name": "Zoë",
            "images": [r"C:\data\images\1\1766440000000.png", r"C:\data\images\1\1766440000001.webm"],
            "dna": "genes={ }\n",
            "tags": ["old"],
            "created": 1_766_440_000_000_i64,
            "modified": 1_766_440_000_001_i64,
            "status": "ready",
            "title": "Queen",
            "variants": 2,
            "coverIndex": 1,
            "_imageUrl": "file:///C:/data/images/1/1766440000000.png",
            "nameColor": "#ebe7dc",
            "titleGlowColor": "#8fb8c9",
            "color": "olive",
            "note": "Mother of #Queens, #queens and\n#kings",
            "mods": { "used": ["one", 2] },
        }],
        "sortMode": "custom",
        "modified": 1_766_440_000_002_i64,
        "theme": null,
    }]);
    let opened = open_json(&folder, &written_by_version_4);
    assert_eq!((&opened.warning, &opened.recovery_file), (&None, &None));
    assert_eq!(
        read_json(&folder.join("galleries.json")),
        written_by_version_4,
        "Opening changes nothing."
    );
    let court = &opened.collections[0];
    assert_eq!(
        (court.sort_mode, court.modified),
        (Some(SortMode::Custom), Some(1_766_440_000_002))
    );
    let zoe = &court.characters[0];
    assert_eq!(zoe.name_color, Some([0xeb, 0xe7, 0xdc]));
    assert_eq!(
        (zoe.title_color, zoe.title_glow_color),
        (None, Some([0x8f, 0xb8, 0xc9]))
    );
    assert_eq!(
        (zoe.created, zoe.modified),
        (Some(1_766_440_000_000), Some(1_766_440_000_001))
    );
    assert_eq!(
        zoe.tags,
        ["queens", "kings"],
        "Tags in the note come first."
    );

    save(&folder, &opened.collections).unwrap();
    let mut expected = written_by_version_4;
    let fields = expected[0]["characters"][0].as_object_mut().unwrap();
    for derived in ["status", "variants", "_imageUrl"] {
        fields.remove(derived);
    }
    fields["tags"] = json!(["queens", "kings"]);
    assert_eq!(read_json(&folder.join("galleries.json")), expected);
    assert_eq!(open(&folder).unwrap().collections, opened.collections);
}

#[test]
fn a_placeholder_title_counts_as_none() {
    let folder = TestFolder::new();
    let opened = open_json(
        &folder,
        &json!([{ "name": "Court", "characters": [{ "id": "a", "name": "A", "title": "Uncatalogued character" }] }]),
    );
    assert_eq!(opened.collections[0].characters[0].title, "");
}

#[test]
fn times_become_milliseconds() {
    let folder = TestFolder::new();
    let times = [
        (json!(1_766_440_000_123_i64), Some(1_766_440_000_123)),
        (json!("1766440000123"), Some(1_766_440_000_123)),
        // Versions 1 and 2 stored seconds.
        (json!(1_729_600_000.25), Some(1_729_600_000_250)),
        (json!("1970-01-01"), Some(0)),
        (json!("2026-12-22"), Some(1_797_897_600_000)),
        (json!("2026-12-22T21:45:00.500Z"), Some(1_797_975_900_500)),
        (
            json!("2026-12-22T22:45:00.5+01:00"),
            Some(1_797_975_900_500),
        ),
        (json!("2026-12-22 16:15-0530"), Some(1_797_975_900_000)),
        (json!("2024-02-29"), Some(1_709_164_800_000)),
        (json!("2026-12-22T23Z"), Some(1_797_980_400_000)),
        (json!("2026-9-1 7:30"), Some(1_788_247_800_000)),
        (json!("2026-12-22T00:00:00-01"), Some(1_797_901_200_000)),
        (json!("yesterday"), None),
        (json!("2026-13-01"), None),
        (json!("2026-00-01"), None),
        (json!("2026-02-29"), None),
        (json!("2026-04-31"), None),
        (json!("2026-12-32"), None),
        (json!("2026-12-+2"), None),
        (json!("2026-12-22T24:00"), None),
        (json!("2026-12-22T21:60"), None),
        (json!("2026-12-22T21:45:00:00"), None),
        (json!("2026-12-22T21:45:00.5.5"), None),
        (json!("2026-12-22T21:45:0.1e2"), None),
        (json!("26-12-22"), None),
        (json!("2026-12-22T21:45+1:00"), None),
        (json!("2026-12-22T21:45+01:99"), None),
        (json!("2026-12-22T21:45+01:000"), None),
        (json!("2026-12-22T21:45Z+01"), None),
        (json!("2026-12-22T21:45Z01"), None),
        (json!("2026-12-22T21:45z0100"), None),
        (json!("2026-12-22T21:45+"), None),
        (json!("2026-12-22T21:45:00."), None),
        (json!("2026-12-22T21:45:00.Z"), None),
        (json!("2026-12-22T21:45+é1"), None),
        (json!("inf"), None),
        (json!(1e300), None),
        (json!(null), None),
    ];
    for (value, expected) in times {
        let opened = open_json(
            &folder,
            &json!([{ "name": "Court", "characters": [{ "id": "a", "name": "A", "created": value }] }]),
        );
        assert_eq!(
            opened.collections[0].characters[0].created, expected,
            "{value}"
        );
    }
}

#[test]
fn damaged_characters_do_not_make_the_archive_unreadable() {
    let folder = TestFolder::new();
    // Earlier versions could cut an emoji in half when they shortened a name.
    let opened = open_text(
        &folder,
        r#"[{ "name": "Crown \ud83d", "characters": [{ "id": "a", "name": "\udc51 \ud83d\udc51 \\ud83d" }] }]"#,
    );
    assert_eq!(opened.warning, None);
    assert_eq!(names(&opened), ["Crown \u{fffd}"]);
    assert_eq!(
        opened.collections[0].characters[0].name,
        "\u{fffd} 👑 \\ud83d"
    );

    let mut content = b"\xef\xbb\xbf".to_vec();
    content.extend(br#"[{ "name": "Caf"#);
    content.push(0xe9);
    content.extend(br#"", "characters": [] }]"#);
    let opened = open_text(&folder, content);
    assert_eq!(
        (opened.warning.as_deref(), names(&opened)),
        (None, vec!["Caf\u{fffd}"])
    );
}

/// JavaScript reads these numbers as infinite and saves them as `null`.
#[test]
fn numbers_that_are_too_large_do_not_make_the_archive_unreadable() {
    let folder = TestFolder::new();
    let opened = open_text(
        &folder,
        r#"[{ "name": "Court 1e400", "size": -9e308, "characters": [{ "id": "a", "name": "\"1e400",
             "note": "1e999 \ud83d", "modified": 1e400, "odd": [1e309,1e308, 5] }] }]"#,
    );
    assert_eq!(opened.warning, None);
    let collection = &opened.collections[0];
    let character = &collection.characters[0];
    assert_eq!(collection.name, "Court 1e400");
    assert_eq!(collection.extra["size"], json!(null));
    assert_eq!(character.name, "\"1e400");
    assert_eq!(character.note, "1e999 \u{fffd}");
    assert_eq!(character.modified, None);
    assert_eq!(character.extra["odd"], json!([null, 1e308, 5]));
}

#[test]
fn records_that_share_an_id_are_separated() {
    let folder = TestFolder::new();
    let twins = json!([
        { "name": "Court", "characters": [{ "id": "twin", "name": "First" }, { "id": "twin", "name": "Second" }] },
        { "name": "Other", "characters": [{ "id": "twin", "name": "Third" }, { "id": "single", "name": "Fourth" }] },
    ]);
    let ids = |opened: &Opened| -> Vec<String> {
        let records = opened
            .collections
            .iter()
            .flat_map(|collection| &collection.characters);
        records.map(|record| record.id.clone()).collect()
    };
    let opened = open_json(&folder, &twins);
    assert_eq!(ids(&opened).iter().collect::<HashSet<_>>().len(), 4);
    assert_eq!(
        (ids(&opened)[0].as_str(), ids(&opened)[3].as_str()),
        ("twin", "single")
    );
    assert_eq!((&opened.warning, &opened.recovery_file), (&None, &None));
    assert_eq!(
        open(&folder).unwrap().collections,
        opened.collections,
        "The new IDs stay."
    );

    // A folder in place of the temporary file makes the write fail.
    fs::create_dir(folder.join("galleries.json.tmp")).unwrap();
    let opened = open_json(&folder, &twins);
    assert_eq!(
        ids(&opened).iter().collect::<HashSet<_>>().len(),
        4,
        "The archive opens anyway."
    );
    assert_eq!(read_json(&folder.join("galleries.json")), twins);
}

#[test]
fn collections_with_the_same_name_are_renamed() {
    let folder = TestFolder::new();
    let named = ["Same", "Same", "Same (2)", "same", "Same"];
    let named = named.map(|name| json!({ "name": name, "characters": [] }));
    let opened = open_json(&folder, &named.to_vec().into());
    let expected = ["Same", "Same (3)", "Same (2)", "same", "Same (4)"];
    assert_eq!(
        names(&opened),
        expected,
        "A new name is never one that is taken."
    );
    assert_eq!(
        opened.warning.as_deref(),
        Some("Some collections had the same name and were renamed, for example to \"Same (3)\".")
    );
    let reopened = open(&folder).unwrap();
    assert_eq!(
        (names(&reopened), &reopened.warning),
        (expected.to_vec(), &None)
    );
}

#[test]
fn long_collection_names_are_shortened() {
    let folder = TestFolder::new();
    let shared = "N".repeat(120);
    let opened = open_json(
        &folder,
        &json!([
            { "name": format!("{shared}a"), "characters": [{ "id": "a", "name": "A" }] },
            { "name": format!("{shared}b"), "characters": [{ "id": "b", "name": "B" }] },
            { "name": "Court", "characters": [] },
        ]),
    );
    assert_eq!(
        names(&opened),
        [
            shared.clone(),
            format!("{} (2)", "N".repeat(116)),
            "Court".into()
        ]
    );
    assert_eq!(opened.collections[1].characters[0].id, "b");
    assert_eq!(
        opened.warning.as_deref(),
        Some("Collection names longer than 120 characters were shortened on load.")
    );
    assert_eq!(opened.recovery_file, None);

    let opened = open_json(
        &folder,
        &json!([{ "name": "L".repeat(121), "characters": [{ "id": "nameless" }, { "id": "odd", "name": "Odd", "title": {} }] }]),
    );
    let name = recovery_name(&opened);
    assert_eq!(
        opened.warning.unwrap(),
        format!(
            "1 damaged entry could not be loaded. 1 character was loaded without its damaged values. A recovery copy of the original archive was saved as {name}. Collection names longer than 120 characters were shortened on load."
        )
    );
}

#[test]
fn an_archive_in_use_is_an_error_and_stays_as_it_is() {
    let folder = TestFolder::new();
    // A folder of the same name makes the read fail like a file that another program holds.
    fs::create_dir(folder.join("galleries.json")).unwrap();
    assert!(open(&folder).unwrap_err().contains("galleries.json"));
    assert_eq!(names_in(&folder), ["galleries.json", "images"]);
}

#[test]
fn saving_replaces_the_archive_completely_or_not_at_all() {
    let folder = TestFolder::new();
    let court = Collection {
        characters: vec![Character::new("Aldith", "")],
        ..Collection::new("Court")
    };
    save(&folder, std::slice::from_ref(&court)).unwrap();
    assert_eq!(
        open(&folder).unwrap().collections,
        std::slice::from_ref(&court)
    );
    assert_eq!(names_in(&folder), ["galleries.json", "images"]);

    let nameless = Collection::new("  ");
    let without_id = Collection {
        characters: vec![Character::default()],
        ..Collection::new("Court")
    };
    for invalid in [nameless, without_id] {
        assert_eq!(
            save(&folder, &[invalid]).unwrap_err(),
            "The archive must contain valid collections and character records."
        );
    }
    fs::create_dir(folder.join("galleries.json.tmp")).unwrap();
    assert!(save(&folder, &[]).is_err());
    assert_eq!(open(&folder).unwrap().collections, [court]);
}

/// The change is taken back then, so what the copy contains is not deleted either.
#[test]
fn a_recovery_copy_stays_when_the_archive_cannot_be_saved() {
    let folder = TestFolder::new();
    let damaged = json!([{ "name": "Court", "characters": [{ "id": "a", "name": "Astrid" }, 7] }]);
    let mut collections = open_json(&folder, &damaged).collections;
    collections[0].characters.clear();
    for others_may_read in [true, false] {
        let held = hold(&folder.join("galleries.json"), others_may_read);
        assert!(save(&folder, &collections).is_err());
        assert_eq!(copies(&folder), 1, "others may read: {others_may_read}");
        drop(held);
    }
    assert_eq!(save(&folder, &collections).unwrap().copies_removed, 1);
}

#[test]
fn a_recovery_copy_in_use_does_not_undo_a_save() {
    let folder = TestFolder::new();
    let damaged = json!([{ "name": "Court", "characters": [{ "id": "a", "name": "Astrid" }, 7] }]);
    let opened = open_json(&folder, &damaged);
    let name = recovery_name(&opened);
    let mut collections = opened.collections;
    collections[0].characters.clear();
    let held = hold(&folder.join(&name), true);
    let saved = save(&folder, &collections).unwrap();
    assert_eq!(saved.copies_removed, 0);
    let problem = saved.problem.expect("the user has to know");
    assert!(problem.contains(&name), "{problem}");
    drop(held);
    assert_eq!(open(&folder).unwrap().collections, collections);
}

#[test]
fn recovery_copies_do_not_outlive_what_the_user_deletes() {
    let folder = TestFolder::new();
    let private = json!({ "id": "private", "name": "Private record", "note": "private note" });
    let damaged = json!([{ "name": "Private Court", "characters": [private, { "id": "broken", "name": "Broken", "dna": 5 }] }]);
    let removes = |copies_removed| {
        Ok(Saved {
            copies_removed,
            problem: None,
        })
    };

    let mut collections = open_json(&folder, &damaged).collections;
    collections[0].characters[0].note = "edited note".into();
    assert_eq!(save(&folder, &collections), removes(0));
    assert_eq!(
        copies(&folder),
        1,
        "An edit that removes nothing leaves the copy alone."
    );
    collections[0].characters.clear();
    assert_eq!(save(&folder, &collections), removes(1));
    assert_eq!(
        copies(&folder),
        0,
        "A deleted character must not survive in a copy."
    );

    let mut collections = open_json(&folder, &damaged).collections;
    collections[0].name = "Renamed Court".into();
    assert_eq!(
        (save(&folder, &collections), copies(&folder)),
        (removes(1), 0),
        "Neither must an old name."
    );

    let collections = open_json(&folder, &damaged).collections;
    fs::write(folder.join("galleries.json"), "{ broken").unwrap();
    fs::write(
        folder.join("galleries.json.corrupt-notes.txt"),
        "a file of the user",
    )
    .unwrap();
    assert_eq!(
        save(&folder, &collections),
        removes(1),
        "Nobody knows what the archive contained."
    );
    assert_eq!(
        names_in(&folder),
        [
            "galleries.json",
            "galleries.json.corrupt-notes.txt",
            "images"
        ]
    );
}
