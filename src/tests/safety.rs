//! What must never happen to the user's archive.

use rune::Key;

use super::*;

#[test]
fn an_archive_without_characters_shows_a_sample_that_is_never_saved() {
    let mut test = Test::open(&[Collection::new("Default"), Collection::new("Keep")]);
    assert!(test.s().is_sample());
    assert_eq!(test.names().len(), 6);
    test.click("start-empty");
    assert!(!test.s().is_sample());
    let names: Vec<&str> = test
        .s()
        .collections
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["Default", "Keep"]);
}

#[test]
fn the_first_character_leaves_the_sample_unless_it_cannot_be_saved() {
    let mut test = Test::open(&[Collection::new("Default")]);
    let has_title = |id: &String| !test.s().character(id).unwrap().title.is_empty();
    let ruler = test.s().visible_ids().into_iter().find(has_title).unwrap();
    test.click(&format!("card-{ruler}"));
    test.break_saving(true);
    test.ctrl('n');
    test.write("Olga");
    test.press(Key::Enter);
    test.says("No record was added");
    assert!(test.s().is_sample());
    assert_eq!(test.names().len(), 6);
    let open = test.s().selected_character().expect("it is open again");
    assert_eq!(open.id, ruler);
    assert_eq!(test.s().title.edit.text.to_string(), open.title);

    test.break_saving(false);
    test.ctrl('n');
    test.write("Olga");
    test.press(Key::Enter);
    test.says("Record created.");
    assert!(!test.s().is_sample());
    let saved = test.saved();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].characters[0].name, "Olga");
}

/// As in version 4, it can be changed until the first real character or the next start.
#[test]
fn nothing_that_happens_to_the_sample_is_saved() {
    let mut test = Test::open(&[Collection::new("Default")]);
    let first = format!("card-{}", test.s().at(test.s().visible()[0]).id);
    test.click(&first);
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("Character record deleted.");
    std::thread::sleep(Duration::from_millis(50));
    test.frames();
    let message = test.s().toast.as_ref().map(|toast| toast.message.clone());
    assert_eq!(message, None, "it has no portrait files that could be left");
    assert_eq!(test.names().len(), 5);
    assert!(test.s().is_sample() && test.saved()[0].characters.is_empty());
}

#[test]
fn the_sample_cannot_be_moved_or_exported() {
    let mut test = Test::open(&[Collection::new("Default")]);
    let first = format!("card-{}", test.s().at(test.s().visible()[0]).id);
    test.right_click(&first);
    assert!(!test.shows("popup"));
    test.ctrl('e');
    test.says("Start a local collection before exporting it.");
    test.click(&first);
    test.click("manage");
    test.click("customize-appearance");
    test.click("Name color-Gold");
    test.click("dialog-confirm");
    test.says("Preview appearance updated for this session.");
    assert!(test.saved()[0].characters.is_empty());
}

/// Holds the archive open the way another program would.
fn held(data_dir: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    let file = data_dir.join("galleries.json");
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .unwrap()
}

#[test]
fn an_archive_in_use_is_not_overwritten_and_can_be_opened_later() {
    let mut holder = None;
    let test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        holder = Some(held(data_dir));
    });
    let mut test = test.opened();
    assert!(matches!(test.s().archive, ArchiveState::Failed(_)));
    assert!(test.shows("try-again"));
    test.says("Your archive could not be opened.");

    /* Nothing may be saved now: the gallery only shows an empty collection. */
    test.ctrl('n');
    test.write("Olga");
    test.press(Key::Enter);
    test.says("No record was added");
    test.ctrl('s');
    test.says("because your archive is not open");
    test.click("import");
    test.says("because your archive is not open");

    drop(holder);
    assert_eq!(
        test.saved()[0].characters.len(),
        3,
        "the archive is untouched"
    );
    test.click("try-again");
    test.until("the archive is open", |s| s.archive == ArchiveState::Open);
    assert_eq!(test.names(), ["Astrid", "Zoe", "Matilda"]);
}

/// Every attempt also writes, so two at once could spoil each other.
#[test]
fn only_one_attempt_to_open_the_archive_runs_at_a_time() {
    let mut holder = None;
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        holder = Some(held(data_dir));
    })
    .opened();
    let messages = |test: &Test| test.s().toast.as_ref().map_or(0, |toast| toast.id);
    let before = messages(&test);
    test.rt.update(|s, _| {
        s.try_again();
        assert_eq!(s.archive, ArchiveState::Opening);
        s.try_again();
    });
    test.until("it failed again", |s| {
        matches!(s.archive, ArchiveState::Failed(_))
    });
    std::thread::sleep(Duration::from_millis(50));
    test.frames();
    assert_eq!(messages(&test), before + 1);
    drop(holder);
    test.click("try-again");
    test.until("the archive is open", |s| s.archive == ArchiveState::Open);
    test.rt.update(|s, _| s.try_again());
    assert_eq!(test.s().archive, ArchiveState::Open);
}

#[test]
fn a_damaged_archive_is_reported_and_its_copy_goes_with_the_deleted_record() {
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        let file = data_dir.join("galleries.json");
        let text = fs::read_to_string(&file).unwrap();
        let damaged = text.replacen("\"characters\": [", "\"characters\": [ 7,", 1);
        assert_ne!(damaged, text);
        fs::write(file, damaged).unwrap();
    })
    .opened();
    let copies = |test: &Test| {
        let files = fs::read_dir(&test.s().data_dir).unwrap();
        files
            .filter(|f| {
                f.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".corrupt-")
            })
            .count()
    };
    assert!(test.s().warning.as_ref().unwrap().contains("recovery copy"));
    assert_eq!(test.names().len(), 3);
    assert_eq!(copies(&test), 1);
    test.click("card-m");
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("deleted");
    assert_eq!(copies(&test), 0, "a copy would keep what the user deleted");
    assert_eq!(test.s().warning, None);
}

#[test]
fn the_user_hears_about_a_copy_that_cannot_be_deleted() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut holder = None;
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        let copy = data_dir.join("galleries.json.corrupt-1");
        fs::write(&copy, "an older archive").unwrap();
        let mut held = fs::OpenOptions::new();
        holder = Some(held.read(true).share_mode(1).open(copy).unwrap());
    })
    .opened();
    test.click("card-m");
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("a recovery copy still contains what you removed");
    assert_eq!(test.saved()[0].characters.len(), 2);
    drop(holder);
}

#[test]
fn settings_in_use_are_not_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut holder = None;
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        let settings = archive::Settings {
            favorites: vec!["m".into()],
            ..Default::default()
        };
        settings.save(data_dir).unwrap();
        let file = data_dir.join("gallery-settings.json");
        holder = Some(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(file)
                .unwrap(),
        );
    })
    .opened();
    test.click("card-a");
    test.click("quick-favorite");
    test.says("another program is using your gallery settings");
    drop(holder);
    test.click("quick-favorite");
    assert_eq!(test.s().settings.favorites, ["m", "a"]);
}

#[test]
fn closing_waits_for_the_last_save() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-title");
    test.write("Last words");
    test.press(Key::Enter);
    test.rt.request_quit(rune::QuitReason::User);
    test.rt.frame(0.02);
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].characters[2].title, "Last words");
}

/// The program can end as soon as Rune has asked it to quit.
#[test]
fn a_shutdown_of_windows_waits_for_the_last_save() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-title");
    test.write("Last words");
    test.rt.request_quit(rune::QuitReason::SessionEnd);
    assert!(test.s().saver.is_idle());
    assert_eq!(test.saved()[0].characters[2].title, "Last words");

    /* The user can cancel the shutdown and go on. */
    test.rt
        .update(|s, tx| s.delete_characters(vec!["a".into()], tx));
    test.says("deleted");
    assert_eq!(test.saved()[0].characters.len(), 2);
}

#[test]
fn the_archive_is_where_version_4_left_it() {
    let roaming = PathBuf::from(r"C:\Users\Ada\AppData\Roaming");
    let archive = r"C:\Users\Ada\AppData\Roaming\ck3-character-gallery\character_gallery_data";
    assert_eq!(crate::users_archive(roaming), Path::new(archive));
}

const LIMIT: Duration = Duration::from_secs(5);

fn ids(collection: &Collection) -> Vec<&str> {
    let characters = collection.characters.iter();
    characters.map(|c| c.id.as_str()).collect()
}

/// Another program can hold the archive for a moment. What is saved before and after that must
/// not get lost when the save in between is taken back.
#[test]
fn a_change_that_a_later_save_contains_is_not_taken_back() {
    let mut test = Test::open(&court());
    test.break_saving(true);
    test.rt.update(|s, tx| {
        s.delete_characters(vec!["a".into()], tx);
        s.ask_transfer(vec!["m".into()], tx);
        s.transfer(false, tx);
    });
    test.s().saver.wait(LIMIT);
    test.break_saving(false);
    test.rt
        .update(|s, tx| s.add_character("Olga", "", "Court", true, tx, |_, _, _| {}));
    test.until("everything is saved", |s| !s.is_saving());
    let olga = test.s().selected.clone().unwrap();
    for collections in [&test.saved(), &test.s().collections] {
        assert_eq!(ids(&collections[0]), ["z", olga.as_str()]);
        assert_eq!(ids(&collections[1]), ["e", "m"]);
    }
}

#[test]
fn changes_that_cannot_be_saved_are_taken_back_one_by_one() {
    let mut test = Test::open(&court());
    test.break_saving(true);
    test.rt.update(|s, tx| {
        s.delete_characters(vec!["a".into(), "m".into()], tx);
        s.select(Some("z".into()), tx);
        s.edit_notes(tx);
    });
    test.write("Typed");
    test.rt.update(|s, tx| {
        s.save_notes(tx);
        s.rename_collection("Court", "Hof", tx).unwrap();
        s.add_character("Olga", "", "Hof", false, tx, |_, _, _| {});
        s.delete_collections(vec!["Hof".into()], tx);
    });
    test.until("nothing more is saved", |s| !s.is_saving());
    test.says("could not be saved");
    let names: Vec<&str> = test.s().collections.iter().map(|c| &*c.name).collect();
    assert_eq!(names, ["Court", "Wessex"]);
    assert_eq!(ids(&test.s().collections[0]), ["z", "a", "m"]);

    /* Only what was typed stays, and is part of the next save. */
    assert_eq!(test.s().character("z").unwrap().note, "Typed");
    test.break_saving(false);
    test.ctrl('s');
    test.says("Archive saved.");
    assert_eq!(test.saved()[0].characters[0].note, "Typed");
    assert_eq!(ids(&test.saved()[0]), ["z", "a", "m"]);
}

#[test]
fn a_record_that_comes_back_still_has_its_portrait() {
    let mut test = Test::unopened(|data_dir| {
        let image = archive::save_portrait(data_dir, "a", b"a picture", "png").unwrap();
        let mut start = court();
        for id in [1, 2] {
            start[0].characters[id].images = vec![image.display().to_string()];
        }
        archive::save(data_dir, &start).unwrap();
    })
    .opened();
    let shared = test.s().character("a").unwrap().images[0].clone();
    let file = archive::resolve_image(&test.s().data_dir, &shared);
    test.rt
        .update(|s, tx| s.delete_characters(vec!["a".into()], tx));
    test.s().saver.wait(LIMIT);
    test.break_saving(true);
    test.rt
        .update(|s, tx| s.delete_characters(vec!["m".into()], tx));
    test.until("the second one is back", |s| s.character("m").is_some());
    test.says("could not be saved");
    std::thread::sleep(Duration::from_millis(50));
    assert!(file.is_file(), "the other record still needs it");

    test.break_saving(false);
    test.rt
        .update(|s, tx| s.delete_characters(vec!["m".into()], tx));
    test.until("the file is gone as well", |_| !file.exists());
}

#[test]
fn nothing_is_created_before_the_archive_is_open() {
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
    });
    test.rt.update(|s, tx| {
        s.add_character("Olga", "", "Court", true, tx, |_, id, _| {
            assert!(id.is_none())
        })
    });
    let test = test.opened();
    assert_eq!(test.names().len(), 3);
}
