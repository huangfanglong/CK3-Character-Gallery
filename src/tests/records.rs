//! Creating, changing, moving and deleting characters, and taking it back when saving fails.

use rune::Key;

use super::*;
use crate::gallery::{Dialog, QuickTab};

#[test]
fn a_new_character_is_named_saved_and_opened() {
    let mut test = Test::open(&court());
    test.ctrl('n');
    test.write("  Olga of Kyiv ");
    test.press(Key::Enter);
    test.says("Record created. Add a portrait when ready.");
    assert_eq!(test.s().selected_character().unwrap().name, "Olga of Kyiv");
    let saved = &test.saved()[0].characters[3];
    assert_eq!(saved.name, "Olga of Kyiv");
    assert!(saved.created.is_some() && saved.modified == saved.created);
}

#[test]
fn a_character_without_a_name_is_not_created() {
    let mut test = Test::open(&court());
    test.click("new-character");
    test.write("   ");
    test.press(Key::Enter);
    assert!(test.shows("dialog-name"));
    test.press(Key::Escape);
    assert!(!test.shows("dialog-name"));
    assert_eq!(test.s().collections[0].characters.len(), 3);
}

#[test]
fn a_character_that_cannot_be_saved_does_not_stay() {
    let mut test = Test::open(&court());
    test.break_saving(true);
    test.ctrl('n');
    test.write("Olga");
    test.click("dialog-confirm");
    test.says("could not be saved. No record was added.");
    assert_eq!(test.s().collections[0].characters.len(), 3);
    assert_eq!(test.s().selected, None);
    test.break_saving(false);
    test.ctrl('s');
    test.says("Archive saved.");
}

#[test]
fn names_can_be_changed_where_they_stand() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-name");
    test.write(" of Canossa");
    test.press(Key::Enter);
    test.says("Character record renamed.");
    assert_eq!(test.saved()[0].characters[2].name, "Matilda of Canossa");

    test.click("quick-name");
    test.write("!");
    test.press(Key::Escape);
    assert_eq!(test.s().character("m").unwrap().name, "Matilda of Canossa");
    assert!(
        test.shows("quick-look"),
        "Escape only ends the change of the name"
    );

    test.click("quick-name");
    test.ctrl('a');
    test.press(Key::Backspace);
    test.press(Key::Enter);
    test.says("Character name cannot be empty.");
    assert!(test.shows("rename-character"));
}

/// Ctrl+F closes Quick Look and the field in it before that one notices that it is left.
#[test]
fn a_name_that_is_being_typed_is_kept_when_the_search_opens() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-name");
    test.write(" of Canossa");
    test.ctrl('f');
    test.says("Character record renamed.");
    assert_eq!(test.saved()[0].characters[2].name, "Matilda of Canossa");
    assert!(!test.shows("quick-look"));
    test.write("canossa");
    assert_eq!(test.names(), ["Matilda of Canossa"], "the search is ready");

    test.click("card-m");
    test.click("quick-name");
    test.ctrl('a');
    test.press(Key::Backspace);
    test.ctrl('f');
    test.says("Character name cannot be empty.");
    assert_eq!(test.names(), ["Matilda of Canossa"]);
    assert!(test.s().rename.is_none() && !test.shows("quick-look"));
}

#[test]
fn a_title_is_saved_when_its_field_is_left() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-title");
    test.write("Countess of Tuscany");
    test.click("quick-tab-DNA");
    test.says("Character title saved.");
    assert_eq!(test.s().quick_tab, QuickTab::Dna);
    assert_eq!(test.saved()[0].characters[2].title, "Countess of Tuscany");

    test.click("quick-title");
    test.write("nonsense");
    test.press(Key::Escape);
    assert_eq!(
        test.s().character("m").unwrap().title,
        "Countess of Tuscany"
    );
}

#[test]
fn a_typed_title_is_kept_when_another_character_is_opened_or_the_gallery_closes() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.click("quick-title");
    test.write("!");
    test.click("next-character");
    test.says("Character title saved.");
    assert!(test.s().character("a").unwrap().title.ends_with('!'));
    test.click("quick-title");
    test.write("Late");
    test.rt.request_quit(rune::QuitReason::User);
    test.frames();
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].characters[0].title, "Late");
}

#[test]
fn a_typed_name_is_kept_when_the_gallery_closes() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-name");
    test.write(" of Canossa");
    test.rt.request_quit(rune::QuitReason::User);
    test.frames();
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].characters[2].name, "Matilda of Canossa");
}

#[test]
fn ctrl_n_does_not_close_an_editor() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-tab-Notes");
    test.click("note");
    test.write("A long note");
    test.ctrl('n');
    assert!(matches!(test.s().dialog, Some(Dialog::Notes { .. })));
    test.ctrl('s');
    test.until("the note is saved", |s| s.dialog.is_none());
    assert_eq!(test.s().character("m").unwrap().note, "A long note");
    test.ctrl('n');
    assert!(matches!(test.s().dialog, Some(Dialog::NewCharacter { .. })));
}

#[test]
fn notes_become_tags() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-tab-Notes");
    test.click("note");
    test.write("From the #Italian pack, #noble");
    test.click("save-note");
    test.says("Notes and tags saved.");
    let saved = &test.saved()[0].characters[2];
    assert_eq!(saved.note, "From the #Italian pack, #noble");
    assert_eq!(saved.tags, ["italian", "noble"]);
}

#[test]
fn dna_can_be_edited_undone_and_homogenized() {
    let mut test = Test::open(&court());
    test.click("card-z");
    test.click("workbench");
    test.ctrl('a');
    test.write("eye={ \"blue\" 1 \"green\" 2 }");
    test.click("homogenize-dna");
    let text = |test: &Test| match &test.s().dialog {
        Some(Dialog::Dna { text, .. }) => text.text.to_string(),
        _ => panic!("the workbench is closed"),
    };
    assert_eq!(text(&test), "eye={ \"blue\" 1 \"blue\" 1 }");
    test.click("clear-dna");
    assert_eq!(text(&test), "");
    test.rt.update(|s, _| match &mut s.dialog {
        Some(Dialog::Dna { text, .. }) => {
            text.undo();
        }
        _ => unreachable!(),
    });
    assert_eq!(text(&test), "eye={ \"blue\" 1 \"blue\" 1 }");
    test.ctrl('s');
    test.says("DNA saved to the archive.");
    assert_eq!(
        test.saved()[0].characters[0].dna,
        "eye={ \"blue\" 1 \"blue\" 1 }"
    );
}

#[test]
fn copied_dna_opens_a_new_record_or_the_workbench() {
    let mut test = Test::open(&court());
    let copied = ClipboardContent::new(dna());
    test.ctrl('v');
    test.clipboard(&copied);
    test.write("From DNA");
    test.press(Key::Enter);
    test.says("Record created with clipboard DNA.");
    assert_eq!(test.saved()[0].characters[3].dna, dna().trim());

    /* DNA that is there already is only replaced after a question, and only when saved. */
    test.press(Key::Escape);
    test.click("card-z");
    test.ctrl('v');
    test.clipboard(&copied);
    assert!(matches!(test.s().dialog, Some(Dialog::ReplaceDna { .. })));
    test.press(Key::Enter);
    assert!(matches!(test.s().dialog, Some(Dialog::Dna { .. })));
    assert_eq!(test.s().character("z").unwrap().dna, "abc");
    test.press(Key::Enter);
    test.says("DNA saved to the archive.");
    assert_eq!(test.saved()[0].characters[0].dna, dna().trim());

    test.ctrl('v');
    test.clipboard(&ClipboardContent::new("just some words"));
    assert!(test.s().dialog.is_none());
}

#[test]
fn dna_is_copied_with_the_keyboard_and_the_button() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.ctrl('c');
    let copy = test.rt.take_copy_request().unwrap();
    assert_eq!(copy.content().text(), dna());
    test.rt.complete_copy(copy.id().unwrap(), Ok(()));
    test.says("DNA copied to clipboard.");
    assert!(test.s().wave.is_some());

    test.click("copy-dna");
    let copy = test.rt.take_copy_request().unwrap();
    let refused = rune::CopyError::Failed("in use".into());
    test.rt.complete_copy(copy.id().unwrap(), Err(refused));
    test.says("DNA could not be copied to the clipboard.");

    test.press(Key::Right);
    test.press(Key::Right);
    test.click("copy-dna");
    test.says("This character has no DNA yet.");
}

#[test]
fn the_wave_after_copying_starts_at_once_and_ends() {
    let copy_dna = |test: &mut Test| {
        test.ctrl('c');
        let copy = test.rt.take_copy_request().unwrap();
        test.rt.complete_copy(copy.id().unwrap(), Ok(()));
        test.until("the wave runs", |s| s.wave.is_some());
    };
    let mut test = Test::open(&court());
    test.click("card-a");
    /* The clock of shaders stands still during a minute in which nothing moves. */
    test.rt.frame_after_gap(60.0);
    copy_dna(&mut test);
    let age = test.rt.t - test.s().wave.unwrap().started;
    assert!((0.0..1.0).contains(&age), "the wave is {age} seconds old");
    for _ in 0..4 {
        test.frames();
    }
    assert!(test.s().wave.is_none());

    /* It also ends when the window was covered meanwhile, and with its character. */
    copy_dna(&mut test);
    test.rt.frame_after_gap(4.0);
    assert!(test.s().wave.is_none());
    copy_dna(&mut test);
    test.press(Key::Right);
    assert!(test.s().wave.is_none());
}

#[test]
fn colors_are_previewed_mixed_and_saved() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.click("manage");
    test.click("customize-appearance");
    test.click("Name color-Copper");
    test.click("custom-Title glow");
    test.click("mix-code");
    test.ctrl('a');
    test.write("#0a0b0c");
    test.click("dialog-confirm");
    test.says("Character appearance saved.");
    let saved = test.saved()[0].characters[1].clone();
    assert_eq!(saved.name_color, Some([0xdf, 0x96, 0x6d]));
    assert_eq!(saved.title_color, None);
    assert_eq!(saved.title_glow_color, Some([0x0a, 0x0b, 0x0c]));
}

#[test]
fn a_character_is_deleted_after_a_question_and_comes_back_if_that_fails() {
    let mut test = Test::open(&court());
    test.click("card-z");
    test.press(Key::Delete);
    test.press(Key::Escape);
    assert_eq!(test.s().collections[0].characters.len(), 3);

    test.break_saving(true);
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("could not be saved");
    assert_eq!(test.s().selected.as_deref(), Some("z"));
    assert_eq!(test.s().collections[0].characters[0].id, "z");

    test.break_saving(false);
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("Character record deleted.");
    let ids: Vec<String> = test.saved()[0]
        .characters
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(ids, ["a", "m"]);
}

#[test]
fn several_characters_are_chosen_and_deleted_together() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.press(Key::Escape);
    test.ctrl_click("card-a");
    test.click("card-m");
    assert_eq!(test.s().picked.as_ref().unwrap().len(), 2);
    test.click("pick-shown");
    assert_eq!(test.s().picked.as_ref().unwrap().len(), 3);
    test.click("pick-shown");
    assert_eq!(test.s().picked.as_ref().unwrap().len(), 0);
    test.click("card-a");
    test.click("card-z");
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("2 characters deleted.");
    assert!(test.s().picked.is_none());
    assert_eq!(test.saved()[0].characters.len(), 1);
}

#[test]
fn a_right_click_beside_the_chosen_ones_chooses_anew() {
    let mut test = Test::open(&court());
    test.ctrl_click("card-a");
    test.click("card-m");
    test.right_click("card-m");
    assert_eq!(test.s().picked.as_ref().unwrap().len(), 2);
    test.press(Key::Escape);
    test.right_click("card-z");
    let picked: Vec<&String> = test.s().picked.as_ref().unwrap().iter().collect();
    assert_eq!(picked, ["z"]);
}

#[test]
fn records_are_moved_and_copied_to_another_collection() {
    let mut test = Test::open(&court());
    test.right_click("card-a");
    test.click("context-transfer");
    test.click("copy-records");
    test.says("Record copied to Wessex.");
    let saved = test.saved();
    assert_eq!(saved[0].characters.len(), 3);
    assert_eq!(saved[1].characters[1].name, "Astrid");
    assert_ne!(saved[1].characters[1].id, "a");

    test.press(Key::Escape);
    test.break_saving(true);
    test.right_click("card-a");
    test.click("context-transfer");
    test.click("dialog-confirm");
    test.says("could not be saved");
    assert_eq!(test.s().collections[0].characters[1].id, "a");
    assert_eq!(test.s().collections[1].characters.len(), 2);
    assert_eq!(test.s().selected.as_deref(), Some("a"));

    test.press(Key::Escape);
    test.ctrl_click("card-a");
    test.click("card-m");
    test.right_click("card-a");
    test.click("context-transfer");
    test.click("dialog-confirm");
    test.says("could not be saved");
    assert_eq!(test.s().picked.as_ref().unwrap().len(), 2);

    test.press(Key::Escape);
    test.break_saving(false);
    test.ctrl_click("card-a");
    test.click("card-m");
    test.right_click("card-a");
    test.click("context-transfer");
    test.click("dialog-confirm");
    test.says("2 records moved to Wessex.");
    assert!(test.s().picked.is_none());
    let saved = test.saved();
    assert_eq!(
        (saved[0].characters.len(), saved[1].characters.len()),
        (1, 4)
    );
}

#[test]
fn the_destination_of_a_transfer_can_be_chosen() {
    let mut start = court();
    start.push(Collection::new("Third"));
    let mut test = Test::open(&start);
    test.right_click("card-m");
    test.click("context-transfer");
    test.click("transfer-target");
    test.click("transfer-Third");
    test.click("dialog-confirm");
    test.says("Record moved to Third.");

    /* With the keyboard: the list opens at the chosen one, and Escape only closes the list. */
    test.right_click("card-a");
    test.click("context-transfer");
    test.press(Key::Enter);
    assert!(test.shows("transfer-Third"));
    test.press(Key::Down);
    test.press(Key::Escape);
    assert!(!test.shows("transfer-Third") && test.shows("transfer-target"));
    test.press(Key::Enter);
    test.press(Key::Down);
    test.press(Key::Enter);
    test.click("dialog-confirm");
    test.says("Record moved to Third.");
}

#[test]
fn a_duplicate_gets_a_new_id_and_is_opened() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.ctrl('d');
    test.says("Character record duplicated in Court.");
    let duplicate = test.s().selected_character().unwrap().clone();
    assert_eq!(duplicate.name, "Astrid (Copy)");
    assert_ne!(duplicate.id, "a");
    assert_eq!(test.saved()[0].characters.len(), 4);
}

/// Copying the portraits takes a moment, and the user goes on.
#[test]
fn a_duplicate_finds_its_place_after_a_rename() {
    let mut test = Test::open(&court());
    test.rt.update(|s, tx| {
        s.select(Some("a".into()), tx);
        s.duplicate_character(tx);
        s.rename_collection("Court", "Hof", tx).unwrap();
    });
    test.says("Character record duplicated in Hof.");
    assert_eq!(test.saved()[0].characters.len(), 4);

    test.rt.update(|s, tx| {
        s.duplicate_collection(tx);
        s.rename_collection("Hof", "Court", tx).unwrap();
    });
    test.until("the copy is there", |s| s.collections.len() == 3);
    let names: Vec<&str> = test.s().collections.iter().map(|c| &*c.name).collect();
    assert_eq!(names, ["Court", "Hof Copy", "Wessex"]);
}

#[test]
fn text_fields_keep_their_own_keys() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.press(Key::Escape);
    test.ctrl('f');
    test.write("Astrid");
    test.press(Key::Delete);
    test.press(Key::Left);
    test.press(Key::Function(2));
    assert!(test.s().dialog.is_none());
    assert_eq!(test.s().selected, None);
}

/// Something that ends in the background can change what is selected.
#[test]
fn notes_belong_to_the_character_they_were_opened_for() {
    let mut test = Test::open(&court());
    test.rt.update(|s, tx| {
        s.duplicate_collection(tx);
        s.select(Some("m".into()), tx);
        s.edit_notes(tx);
    });
    test.until("the copy is there", |s| s.collections.len() == 3);
    test.write("Typed meanwhile");
    test.click("save-note");
    test.says("Notes and tags saved.");
    assert_eq!(test.s().character("m").unwrap().note, "Typed meanwhile");
    assert_eq!(test.s().selected.as_deref(), Some("m"));

    test.rt.update(|s, tx| {
        s.duplicate_character(tx);
        s.edit_notes(tx);
    });
    test.until("the copy is there", |s| {
        s.collections[0].characters.len() == 4
    });
    test.write("!");
    test.click("save-note");
    test.says("Notes and tags saved.");
    assert!(test.s().character("m").unwrap().note.contains('!'));

    test.break_saving(true);
    test.rt.update(|s, tx| {
        s.delete_characters(vec!["z".into()], tx);
        s.select(Some("m".into()), tx);
        s.edit_notes(tx);
    });
    test.says("could not be saved");
    test.break_saving(false);
    test.ctrl('a');
    test.write("Mine");
    test.click("save-note");
    test.says("Notes and tags saved.");
    let saved = &test.saved()[0].characters;
    let note = |id: &str| saved.iter().find(|c| c.id == id).unwrap().note.as_str();
    assert_eq!((note("m"), note("z")), ("Mine", ""));
}

#[test]
fn an_editor_stays_open_when_its_character_is_gone() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.rt.update(|s, tx| {
        s.edit_notes(tx);
        s.collections[0].characters.pop();
    });
    test.write("Typed in vain");
    test.click("save-note");
    test.says("no longer available");
    assert!(
        matches!(&test.s().dialog, Some(Dialog::Notes { text, .. }) if text.text == *"Typed in vain")
    );
}
