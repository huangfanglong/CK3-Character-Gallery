//! Collections: creating, renaming, duplicating, deleting, importing and exporting.

use rune::Key;

use super::*;
use crate::gallery::Dialog;

#[test]
fn a_collection_is_created_and_opened() {
    let mut test = Test::open(&court());
    test.click("new-collection");
    test.write("The Baltic Court");
    test.press(Key::Enter);
    test.says("Collection created.");
    assert_eq!(test.s().open, "The Baltic Court");
    assert_eq!(test.saved().len(), 3);
}

#[test]
fn collection_names_are_unique_and_not_too_long() {
    let mut test = Test::open(&court());
    test.click("new-collection");
    test.write("wessex");
    test.press(Key::Enter);
    test.says("A collection with that name already exists.");
    assert!(test.shows("dialog-name"));
    test.ctrl('a');
    test.write(&"x".repeat(130));
    test.press(Key::Enter);
    test.says("Collection created.");
    assert_eq!(test.s().open.len(), 120);
}

#[test]
fn a_collection_is_renamed_where_its_name_stands() {
    let mut test = Test::open(&court());
    test.click("rename-title");
    test.write(" of the North");
    test.press(Key::Enter);
    test.says("Collection renamed.");
    assert_eq!(test.s().open, "Court of the North");
    assert_eq!(test.saved()[0].name, "Court of the North");

    test.click("rename-title");
    test.ctrl('a');
    test.write("WESSEX");
    test.press(Key::Enter);
    test.says("already exists");
    test.press(Key::Escape);
    assert_eq!(test.s().open, "Court of the North");

    test.break_saving(true);
    test.right_click("collection-Wessex");
    test.click("context-rename");
    test.ctrl('a');
    test.write("Kent");
    test.press(Key::Enter);
    test.says("could not be saved");
    assert_eq!(test.s().open, "Wessex");
    test.break_saving(false);
}

#[test]
fn a_collection_is_duplicated_with_everything_in_it() {
    let mut test = Test::open(&court());
    test.right_click("collection-Court");
    test.click("context-duplicate");
    test.says("Collection \"Court Copy\" created.");
    let saved = test.saved();
    assert_eq!(saved[1].name, "Court Copy", "it stands behind the original");
    assert_eq!(saved[1].characters.len(), 3);
    assert_ne!(saved[1].characters[0].id, saved[0].characters[0].id);
}

#[test]
fn deleting_a_collection_opens_another_and_the_last_one_stays() {
    let mut test = Test::open(&court());
    test.click("collection-Court");
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("Collection \"Court\" deleted.");
    assert_eq!(test.s().open, "Wessex");
    test.menu("File", "Delete collection");
    test.says("The last collection cannot be deleted.");
    assert_eq!(test.saved().len(), 1);
}

#[test]
fn several_collections_are_deleted_together() {
    let names = ["A", "B", "C"];
    let start: Vec<Collection> = names
        .iter()
        .map(|name| collection(name, vec![character(name, name, 1)]))
        .collect();
    let mut test = Test::open(&start);
    test.right_click("collection-A");
    test.click("context-select");
    test.click("collection-B");
    assert_eq!(test.s().picked_collections.as_ref().unwrap().len(), 2);

    /* A click anywhere else ends the choice. */
    test.click("sort-button");
    assert!(test.s().picked_collections.is_none());
    test.press(Key::Escape);

    test.ctrl_click("collection-A");
    test.click("collection-B");
    test.break_saving(true);
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("could not be saved");
    assert_eq!(test.s().collections.len(), 3);
    assert_eq!(test.s().picked_collections.as_ref().unwrap().len(), 2);
    test.break_saving(false);

    test.right_click("collection-B");
    test.click("context-delete");
    test.press(Key::Enter);
    test.says("2 collections deleted.");
    assert_eq!(test.saved().len(), 1);

    test.ctrl_click("collection-C");
    test.press(Key::Delete);
    test.says("At least one collection must remain.");
}

#[test]
fn a_collection_survives_export_and_import() {
    let mut test = Test::open(&court());
    let folder = test.folder.join("exports").join("Court");
    fs::create_dir_all(folder.parent().unwrap()).unwrap();
    test.ctrl('e');
    test.rt.resolve_file_dialog(Some(folder.clone())).unwrap();
    test.says("Collection exported to");
    assert!(archive::is_export(&folder));

    /* An export that is there already is only replaced after a question. */
    test.ctrl('e');
    test.rt.resolve_file_dialog(Some(folder.clone())).unwrap();
    test.frames();
    assert!(matches!(
        test.s().dialog,
        Some(Dialog::ReplaceExport { .. })
    ));
    let marked = folder.join("still the old one");
    fs::write(&marked, "").unwrap();
    test.press(Key::Enter);
    assert!(test.s().dialog.is_none(), "Enter means Cancel here");
    std::thread::sleep(Duration::from_millis(50));
    assert!(marked.exists());
    test.ctrl('e');
    test.rt.resolve_file_dialog(Some(folder.clone())).unwrap();
    test.frames();
    test.click("dialog-confirm");
    test.says("Collection exported to");
    assert!(!marked.exists());

    /* A folder with anything else in it is never touched. */
    let other = test.folder.join("exports").join("holiday");
    fs::create_dir_all(&other).unwrap();
    test.ctrl('e');
    test.rt.resolve_file_dialog(Some(other)).unwrap();
    test.says("is not a collection export");

    test.click("import");
    test.rt.resolve_file_dialog(Some(folder)).unwrap();
    test.until("the export is read", |s| {
        matches!(s.dialog, Some(Dialog::Import { .. }))
    });
    test.press(Key::Enter);
    test.says("Collection imported into the archive.");
    assert_eq!(test.s().open, "Court (2)");
    let saved = test.saved();
    assert_eq!(saved[2].characters.len(), 3);
    assert_ne!(saved[2].characters[0].id, saved[0].characters[0].id);
}

#[test]
fn a_folder_without_an_export_is_refused() {
    let mut test = Test::open(&court());
    test.menu("File", "Import collection…");
    let folder = test.folder.clone();
    test.rt.resolve_file_dialog(Some(folder)).unwrap();
    test.says("No characters.json was found");
    test.click("import");
    test.rt.resolve_file_dialog(None).unwrap();
    test.frames();
    assert!(test.s().dialog.is_none());
}

/// A tap on a touchpad ends before the next frame.
#[test]
fn a_tap_on_the_renamed_collection_keeps_it_open() {
    let mut test = Test::open(&court());
    test.click("collection-Wessex");
    test.click("collection-title");
    test.write("!");
    let (x, y) = test.rt.find("collection-Wessex").unwrap();
    test.rt.pointer_move(x, y);
    test.rt.pointer_down(x, y);
    test.rt.pointer_up(x, y);
    test.says("Collection renamed.");
    assert_eq!(test.names(), ["Edith"]);
    assert_eq!(test.s().open, "Wessex!");
}
