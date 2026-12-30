use std::fs;
use std::path::Path;

use archive::{
    Character, Collection, SortMode, duplicate_character, duplicate_collection, export_collection,
    export_folder, import_collection, is_export, read_export,
};
use serde_json::{Value, json};

use crate::{TestFolder, names_in, read_json};

/// A collection with one character, whose two portraits exist in `folder`.
fn court(folder: &Path) -> Collection {
    let images = ["first.png", "second.jpg"].map(|name| {
        let path = folder.join(name);
        fs::write(&path, format!("content of {name}")).unwrap();
        path.to_str().unwrap().to_owned()
    });
    let mut aldith = Character {
        id: "character-1".into(),
        name: "Aldith".into(),
        title: "The Test Character".into(),
        note: "Round-trip note".into(),
        dna: "genes={ hair_color={ 76 255 76 255 } }".into(),
        tags: vec!["english".into(), "test".into()],
        images: images.to_vec(),
        cover_index: 1,
        created: Some(100),
        modified: Some(200),
        name_color: Some([0xdf, 0x96, 0x6d]),
        title_color: Some([0xa9, 0xc1, 0x8e]),
        title_glow_color: Some([0x8f, 0xb8, 0xc9]),
        ..Character::default()
    };
    aldith.extra.insert("color".into(), "olive".into());
    aldith.extra.insert("mods".into(), json!(["one"]));
    let mut court = Collection::new("Court: Test");
    court.characters.push(aldith);
    court.sort_mode = Some(SortMode::Custom);
    court
        .extra
        .insert("private".into(), "not for others".into());
    court
}

fn write_export(folder: &Path, characters: Value) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("characters.json"), characters.to_string()).unwrap();
}

fn contents(images: &[String]) -> Vec<String> {
    images
        .iter()
        .map(|image| fs::read_to_string(image).unwrap())
        .collect()
}

#[test]
fn an_exported_collection_comes_back_complete() {
    let folder = TestFolder::new();
    let court = court(&folder);
    let exports = folder.join("exports");
    let export = export_folder(&exports, &court.name);
    assert_eq!(export, exports.join("Court_ Test"));
    export_collection(&folder, &court, &export, false).unwrap();
    assert_eq!(
        names_in(&export),
        ["characters.json", "gallery.json", "images"]
    );
    assert_eq!(
        names_in(&export.join("images").join("character-1")),
        ["0.png", "1.jpg"]
    );
    let character = &read_json(&export.join("characters.json"))[0];
    assert_eq!(character["images"], json!(["0.png", "1.jpg"]));
    assert_eq!(
        read_json(&export.join("gallery.json")),
        json!({ "formatVersion": 3, "name": "Court: Test", "sortMode": "custom" })
    );

    let found = read_export(&exports).unwrap();
    assert_eq!(
        (found.folder, found.name, found.sort_mode),
        (export, court.name, SortMode::Custom)
    );
    let data_dir = folder.join("data");
    let imported = import_collection(&data_dir, &exports, "Imported Court").unwrap();
    assert_eq!(
        (imported.name.as_str(), imported.sort_mode),
        ("Imported Court", Some(SortMode::Custom))
    );
    let [character] = &imported.characters[..] else {
        panic!("One character expected")
    };
    assert_ne!(character.id, "character-1");
    let images = data_dir.join("images").join(&character.id);
    assert!(
        character
            .images
            .iter()
            .all(|image| Path::new(image).starts_with(&images))
    );
    assert_eq!(
        contents(&character.images),
        ["content of first.png", "content of second.jpg"]
    );
    let mut expected = court.characters[0].clone();
    expected.id = character.id.clone();
    expected.images = character.images.clone();
    expected.extra.shift_remove("mods");
    assert_eq!(
        character, &expected,
        "Everything the gallery knows is still there."
    );
}

#[test]
fn an_export_replaces_only_an_earlier_export() {
    let folder = TestFolder::new();
    let mut court = court(&folder);
    let exports = folder.join("new folder").join("exports");
    let export = exports.join("Chosen Name");
    export_collection(&folder, &court, &export, false).unwrap();
    assert_eq!(
        export_collection(&folder, &court, &export, false).unwrap_err(),
        "The export folder already exists."
    );
    court.characters[0].images.truncate(1);
    // A path from outside can end with a separator.
    export_collection(&folder, &court, &export.join(""), true).unwrap();
    assert_eq!(
        names_in(&export.join("images").join("character-1")),
        ["0.png"]
    );
    assert_eq!(
        names_in(&exports),
        ["Chosen Name"],
        "Nothing else is left behind."
    );

    let unrelated = folder.join("Unrelated");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("keep.txt"), "do not remove").unwrap();
    assert!(!is_export(&unrelated));
    assert_eq!(
        export_collection(&folder, &court, &unrelated, true).unwrap_err(),
        "The existing folder is not a collection export and will not be replaced."
    );
    assert_eq!(names_in(&unrelated), ["keep.txt"]);
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let folder = TestFolder::new();
    let mut court = court(&folder);
    let exports = folder.join("exports");
    let export = exports.join("Court");
    export_collection(&folder, &court, &export, false).unwrap();
    court.characters[0]
        .images
        .push(folder.join("missing.png").to_str().unwrap().into());
    for (target, replace) in [(exports.join("New"), false), (export.clone(), true)] {
        let error = export_collection(&folder, &court, &target, replace).unwrap_err();
        assert!(
            error.starts_with("Could not export portrait \"missing.png\" for Aldith: "),
            "{error}"
        );
        assert_eq!(names_in(&exports), ["Court"]);
    }
    assert_eq!(
        names_in(&export.join("images").join("character-1")),
        ["0.png", "1.jpg"]
    );
}

#[test]
fn unsafe_ids_and_names_stay_inside_the_export() {
    let folder = TestFolder::new();
    let mut court = court(&folder);
    court.characters[0].id = "../../outside".into();
    let export = folder.join("export");
    export_collection(&folder, &court, &export, false).unwrap();
    let id = read_json(&export.join("characters.json"))[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(names_in(&export.join("images")), [id]);

    let parent = Path::new(r"C:\exports");
    for (name, expected) in [
        ("Court", "Court"),
        (r#"a<b>c:d"e/f\g|h?i*j"#, "a_b_c_d_e_f_g_h_i_j"),
        ("Tab\there", "Tab_here"),
        ("The end... ", "The end"),
        ("...", "Collection"),
        ("con", "_con"),
        ("LPT1", "_LPT1"),
        ("Conrad", "Conrad"),
        ("com10", "com10"),
    ] {
        assert_eq!(export_folder(parent, name), parent.join(expected));
    }
}

#[test]
fn the_folder_around_an_export_is_enough_if_it_has_only_one() {
    let folder = TestFolder::new();
    assert_eq!(
        read_export(&folder).unwrap_err(),
        "No characters.json was found in this folder or its immediate subfolders."
    );
    write_export(&folder.join("one"), json!([]));
    let found = read_export(&folder).unwrap();
    assert_eq!(
        (found.name.as_str(), found.sort_mode),
        ("one", SortMode::Recent)
    );
    fs::write(
        folder.join("one").join("gallery.json"),
        r#"{ "name": "  Named  ", "sortMode": "odd" }"#,
    )
    .unwrap();
    let found = read_export(&folder.join("one")).unwrap();
    assert_eq!(
        (found.name.as_str(), found.sort_mode),
        ("Named", SortMode::Recent)
    );

    write_export(&folder.join("two"), json!([]));
    assert_eq!(
        read_export(&folder).unwrap_err(),
        "This folder contains multiple collection exports. Select the collection folder you want to import."
    );
    assert!(read_export(&folder.join("missing")).is_err());
    fs::write(
        folder.join("two").join("characters.json"),
        r#"{ "no": "list" }"#,
    )
    .unwrap();
    assert_eq!(
        import_collection(&folder, &folder.join("two"), "Two").unwrap_err(),
        "characters.json must contain a character list."
    );
}

#[test]
fn odd_values_do_not_stop_an_import() {
    let folder = TestFolder::new();
    let export = folder.join("export");
    let object = json!({ "unexpected": true });
    write_export(
        &export,
        json!([
            null,
            { "id": "nameless" },
            { "id": "objects", "name": "Objects", "dna": "kept", "title": object, "created": object, "modified": "soon",
              "images": ["a.png"], "coverIndex": object, "nameColor": "#000000", "titleColor": "#12345g",
              "imageUrl": "https://example.com/tracker.png" },
            { "id": "portraits", "name": "Portraits", "tags": ["king", 1066, object], "coverIndex": 3,
              "dna": 5, "title": 1066, "note": true,
              "images": ["", r"character_gallery_data\images\1\a.png", null, "b.png"] },
        ]),
    );
    for id in ["objects", "portraits"] {
        let images = export.join("images").join(id);
        fs::create_dir_all(&images).unwrap();
        for name in ["a.png", "b.png"] {
            fs::write(images.join(name), name).unwrap();
        }
    }
    let before = archive::now();
    let imported = import_collection(&folder.join("data"), &export, "Odd Court").unwrap();
    let [objects, portraits] = &imported.characters[..] else {
        panic!("Two characters expected")
    };
    assert_eq!(
        (
            objects.dna.as_str(),
            objects.title.as_str(),
            objects.cover_index
        ),
        ("kept", "", 0)
    );
    assert!(objects.created >= Some(before) && objects.modified >= Some(before));
    assert_eq!(
        (objects.name_color, objects.title_color),
        (Some([0; 3]), None)
    );
    assert!(
        objects.extra.is_empty(),
        "Unknown fields of a foreign file are not taken over."
    );
    assert_eq!(contents(&portraits.images), ["a.png", "b.png"]);
    assert_eq!(portraits.tags, ["king", "1066"]);
    let texts = [&portraits.dna, &portraits.title, &portraits.note];
    assert_eq!(texts, ["", "", ""], "Only text counts as such.");
    assert_eq!(
        portraits.cover_index, 1,
        "The cover is still the same portrait."
    );
}

#[test]
fn the_single_portrait_of_an_old_export_is_imported() {
    let folder = TestFolder::new();
    let export = folder.join("export");
    write_export(
        &export,
        json!([{ "id": "old", "name": "Old", "image": r"character_gallery_data\images\old.png", "created": 1_729_600_000.5 }]),
    );
    fs::create_dir(export.join("images")).unwrap();
    fs::write(export.join("images").join("old.png"), "old portrait").unwrap();
    let imported = import_collection(&folder.join("data"), &export, "Old Court").unwrap();
    assert_eq!(contents(&imported.characters[0].images), ["old portrait"]);
    assert_eq!(imported.characters[0].created, Some(1_729_600_000_500));
}

#[test]
fn a_failed_import_leaves_no_portraits_behind() {
    let folder = TestFolder::new();
    let export = folder.join("export");
    write_export(
        &export,
        json!([
            { "id": "complete", "name": "Complete", "images": ["0.png"] },
            { "id": "missing", "name": "Missing", "images": ["0.png"] },
        ]),
    );
    fs::create_dir_all(export.join("images").join("complete")).unwrap();
    fs::write(
        export.join("images").join("complete").join("0.png"),
        "portrait",
    )
    .unwrap();
    let data_dir = folder.join("data");
    let error = import_collection(&data_dir, &export, "Broken").unwrap_err();
    assert!(
        error.starts_with("Could not import portrait \"0.png\" for Missing: "),
        "{error}"
    );
    assert!(names_in(&data_dir.join("images")).is_empty());
}

#[test]
fn an_import_does_not_reach_outside_the_export() {
    let folder = TestFolder::new();
    let export = folder.join("export");
    write_export(
        &export,
        json!([
            { "id": "..", "name": "Unsafe ID", "images": ["outside.png"] },
            { "id": "safe", "name": "Unsafe Image", "images": [r"..\..\outside.png"] },
        ]),
    );
    fs::write(export.join("outside.png"), "must not be imported").unwrap();
    fs::create_dir_all(export.join("images").join("safe")).unwrap();
    fs::write(
        export.join("images").join("safe").join("outside.png"),
        "own portrait",
    )
    .unwrap();
    let imported = import_collection(&folder.join("data"), &export, "Safe").unwrap();
    assert!(imported.characters[0].images.is_empty());
    assert_eq!(contents(&imported.characters[1].images), ["own portrait"]);
}

#[test]
fn a_duplicate_has_portraits_of_its_own() {
    let folder = TestFolder::new();
    let court = court(&folder);
    let aldith = &court.characters[0];
    let data_dir = folder.join("data");
    let before = archive::now();
    let copy = duplicate_character(&data_dir, aldith, "Aldith (Copy)").unwrap();
    assert_eq!(copy.name, "Aldith (Copy)");
    assert!(copy.created >= Some(before) && copy.modified >= Some(before));
    assert_eq!(contents(&copy.images), contents(&aldith.images));
    assert_eq!(
        (copy.extra.clone(), copy.cover_index),
        (aldith.extra.clone(), 1)
    );
    fs::remove_file(&copy.images[0]).unwrap();
    assert!(Path::new(&aldith.images[0]).exists());

    let copy = duplicate_collection(&data_dir, &court, "Court Copy").unwrap();
    assert_eq!(
        (copy.name.as_str(), copy.sort_mode),
        ("Court Copy", court.sort_mode)
    );
    assert!(copy.modified >= Some(before));
    let character = &copy.characters[0];
    assert!(character.id != aldith.id && character.images != aldith.images);
    assert_eq!(
        (character.created, character.modified),
        (Some(100), Some(200))
    );
    assert_eq!(contents(&character.images), contents(&aldith.images));
}

#[test]
fn a_failed_duplicate_leaves_nothing_behind() {
    let folder = TestFolder::new();
    let mut court = court(&folder);
    let mut broken = Character::new("Broken", "");
    broken.images = vec![court.characters[0].images[0].clone(), "missing.png".into()];
    court.characters.push(broken.clone());
    let data_dir = folder.join("data");
    let errors = [
        duplicate_character(&data_dir, &broken, "Copy").unwrap_err(),
        duplicate_collection(&data_dir, &court, "Copy").unwrap_err(),
    ];
    for error in errors {
        assert!(
            error.starts_with("Could not duplicate portrait \"missing.png\" for Broken: "),
            "{error}"
        );
        assert!(names_in(&data_dir.join("images")).is_empty());
    }
}
