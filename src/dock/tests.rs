//! The dock without a game: the gallery is told that one is in front.

use std::time::Duration;

use archive::DockPosition;
use capture::Event;
use capture::geometry::Rect;
use rune::{ClipboardContent, Key};

use super::*;
use crate::tests::{Test, court, dna};

/// No window has this number, so capturing it always fails.
const NO_WINDOW: isize = 0x7FFF_0000;

fn game(hwnd: isize) -> Option<Game> {
    let area = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let executable = "C:\\Games\\ck3.exe".to_owned();
    Some(Game {
        hwnd,
        pid: 1,
        executable,
        frame: area,
        client: area,
    })
}

/// A gallery that was told that the game is in front.
pub fn playing() -> Test {
    let mut test = Test::open(&court());
    test.rt.update(|s, tx| s.game_changed(game(NO_WINDOW), tx));
    test
}

fn send(test: &mut Test, command: Command) {
    test.rt.update(move |s, tx| s.dock_command(command, tx));
    test.frames();
}

fn draft(test: &mut Test, name: &str, frame: bool) {
    send(test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new(dna()));
    assert!(matches!(
        panel(test),
        Panel::Draft {
            imported: false,
            ..
        }
    ));
    send(
        test,
        Command::Create {
            name: name.into(),
            frame,
        },
    );
}

fn panel(test: &Test) -> Panel {
    test.s().dock.shown.panel.clone()
}

#[track_caller]
fn succeeds(test: &mut Test) {
    test.until("the dock is done", |s| {
        matches!(s.dock.shown.panel, Panel::Success { .. })
    });
}

#[track_caller]
fn fails(test: &mut Test, words: &str) {
    test.until(&format!("the dock says \"{words}\""), |s| {
        match &s.dock.shown.panel {
            Panel::Error { message, .. } => message.contains(words),
            _ => false,
        }
    });
}

fn court_size(test: &Test) -> usize {
    test.s().collections[0].characters.len()
}

#[test]
fn copied_dna_becomes_a_character_that_can_be_taken_back() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    let saved = test.saved()[0].characters[3].clone();
    assert_eq!(
        (saved.name.as_str(), saved.dna.as_str()),
        ("Ragnhild", dna().trim())
    );
    assert_eq!(test.s().selected, None, "the gallery stays as it is");
    send(&mut test, Command::Undo);
    test.until("the character is gone", |s| {
        s.dock.shown.panel == Panel::Compact
    });
    assert_eq!(test.saved()[0].characters.len(), 3);
}

#[test]
fn a_character_without_a_name_gets_one() {
    let mut test = playing();
    draft(&mut test, "", false);
    succeeds(&mut test);
    assert!(!test.s().collections[0].characters[3].name.is_empty());
}

#[test]
fn the_time_to_undo_ends() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    let Panel::Success { undo_until, .. } = panel(&test) else {
        unreachable!()
    };
    assert!((11_000..=12_000).contains(&(undo_until - archive::now())));
    test.rt.state.dock.panel = Panel::Success {
        message: String::new(),
        undo_until: 0,
    };
    send(&mut test, Command::Undo);
    fails(&mut test, "expired");
    assert_eq!(court_size(&test), 4);
}

#[test]
fn a_character_that_was_changed_since_is_not_taken_back() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    test.rt.state.collections[0].characters[3].modified = Some(1);
    send(&mut test, Command::Undo);
    fails(&mut test, "changed since it was created");
    assert_eq!(court_size(&test), 4);
}

#[test]
fn without_copied_dna_there_is_no_draft() {
    let mut test = playing();
    send(&mut test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new("a shopping list"));
    fails(&mut test, "Copy persistent or Base64 DNA");
}

#[test]
fn an_open_editor_is_not_disturbed_and_the_name_is_kept_for_another_try() {
    let mut test = playing();
    test.ctrl('n');
    draft(&mut test, "Keep this name", false);
    fails(&mut test, "Finish or cancel");
    assert!(test.s().dialog.is_some());
    assert_eq!(court_size(&test), 3);
    test.press(Key::Escape);
    send(&mut test, Command::Retry);
    succeeds(&mut test);
    assert_eq!(test.s().collections[0].characters[3].name, "Keep this name");
}

#[test]
fn a_failed_save_adds_nothing_and_can_be_repeated() {
    let mut test = playing();
    test.break_saving(true);
    draft(&mut test, "Ragnhild", false);
    fails(&mut test, "No record was added");
    assert_eq!(court_size(&test), 3);
    test.break_saving(false);
    send(&mut test, Command::Retry);
    succeeds(&mut test);
    assert_eq!(court_size(&test), 4);
}

#[test]
fn a_discarded_character_goes_even_when_its_save_ends_later() {
    let mut test = playing();
    send(&mut test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new(dna()));
    test.rt.update(|s, tx| {
        s.dock_command(
            Command::Create {
                name: "Ragnhild".into(),
                frame: false,
            },
            tx,
        );
        s.dock_command(Command::Discard, tx);
    });
    assert_eq!(panel(&test), Panel::Compact);
    test.until("the save ended", |s| s.dock.draft.is_none());
    test.until("the character is gone", |s| {
        s.collections[0].characters.len() == 3
    });
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].characters.len(), 3);
}

#[test]
fn a_closed_draft_keeps_what_is_being_saved() {
    let mut test = playing();
    send(&mut test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new(dna()));
    test.rt.update(|s, tx| {
        s.dock_command(
            Command::Create {
                name: "Ragnhild".into(),
                frame: false,
            },
            tx,
        );
        s.dock_command(Command::Close, tx);
    });
    test.until("the character is saved", |s| {
        s.collections[0].characters.len() == 4
    });
    test.s().saver.finish(Duration::from_secs(5));
    test.frames();
    assert_eq!(panel(&test), Panel::Compact, "a late save opens nothing");
    assert_eq!(test.saved()[0].characters.len(), 4);
}

#[test]
fn a_portrait_that_fails_leaves_the_character_and_is_not_saved_twice() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    assert_eq!(
        panel(&test),
        Panel::Framing {
            name: "Ragnhild".into()
        }
    );
    send(&mut test, Command::Snapshot);
    fails(&mut test, "no longer");
    assert_eq!(court_size(&test), 4);
    send(&mut test, Command::Retry);
    test.until("the frame is back", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    assert_eq!(court_size(&test), 4);
    send(&mut test, Command::SkipPortrait);
    assert!(matches!(panel(&test), Panel::Success { .. }));

    /* The cross beside the frame removes the new character as well. */
    draft(&mut test, "Sigrid", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    send(&mut test, Command::Discard);
    test.until("the character is gone", |s| {
        s.collections[0].characters.len() == 4
    });
    assert!(test.s().live.is_none());
}

#[test]
fn a_recording_that_fails_is_reported() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    send(&mut test, Command::Record);
    fails(&mut test, "no longer");
    assert!(test.s().live.is_none());
}

#[test]
fn every_step_of_a_recording_is_shown() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    test.rt.update(|s, tx| {
        s.dock_command(Command::Record, tx);
        assert_eq!(
            s.dock.shown.panel,
            Panel::Capturing {
                phase: Phase::Starting
            }
        );
        for (event, phase) in [
            (Event::Started { at: 7 }, Phase::Recording { since: 7 }),
            (
                Event::Searching { until: 9 },
                Phase::Searching {
                    until: 9,
                    finishing: false,
                },
            ),
            (Event::Saving, Phase::Saving),
        ] {
            s.recording_event(s.captures, event, tx);
            assert_eq!(s.dock.shown.panel, Panel::Capturing { phase });
        }
    });
}

#[test]
fn leaving_the_game_ends_the_portrait_but_keeps_the_character() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    test.rt.update(|s, tx| s.game_changed(None, tx));
    fails(&mut test, "still saved");
    assert_eq!(court_size(&test), 4);
    send(&mut test, Command::Retry);
    fails(&mut test, "no longer in the foreground");

    /* The game has a new window when it was restarted. */
    test.rt
        .update(|s, tx| s.game_changed(game(NO_WINDOW + 4), tx));
    send(&mut test, Command::Retry);
    test.until("the frame is back", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    assert_eq!(court_size(&test), 4);
}

#[test]
fn typing_in_the_dock_does_not_count_as_leaving_the_game() {
    let mut test = playing();
    send(&mut test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new(dna()));
    test.rt.update(|s, _| s.dock_editing(true));
    test.rt.update(|s, tx| s.game_changed(None, tx));
    send(
        &mut test,
        Command::Create {
            name: "Ragnhild".into(),
            frame: false,
        },
    );
    succeeds(&mut test);
}

#[test]
fn a_renamed_destination_is_still_the_destination() {
    let mut test = playing();
    send(&mut test, Command::ChooseCollection("Wessex".into()));
    assert_eq!(test.s().dock.shown.collection, "Wessex");
    test.right_click("collection-Wessex");
    test.click("context-rename");
    test.ctrl('a');
    test.write("Mercia");
    test.press(Key::Enter);
    test.says("Collection renamed.");
    assert_eq!(test.s().dock.shown.collection, "Mercia");
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    let saved = test.saved();
    assert_eq!(
        (saved[1].name.as_str(), saved[1].characters.len()),
        ("Mercia", 2)
    );
    let prefs = DockPreferences::load(&test.s().data_dir).unwrap();
    assert_eq!(prefs.collection, "Mercia");
}

#[test]
fn a_new_character_can_be_looked_at_in_the_gallery() {
    let mut test = playing();
    send(&mut test, Command::ChooseCollection("Wessex".into()));
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    send(&mut test, Command::ViewInGallery);
    assert_eq!(test.s().selected_character().unwrap().name, "Ragnhild");
    assert_eq!(test.s().open, "Wessex");
    assert_eq!(panel(&test), Panel::Compact);
}

#[test]
fn a_draft_from_the_sample_goes_into_the_users_own_collection() {
    let mut test = Test::open(&[archive::Collection::new("Default")]);
    test.rt.update(|s, tx| s.game_changed(game(NO_WINDOW), tx));
    assert!(test.s().is_sample());
    assert_eq!(test.s().dock.shown.collections.to_vec(), ["Default"]);
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    assert!(!test.s().is_sample());
    assert_eq!(test.saved()[0].characters[0].name, "Ragnhild");
}

#[test]
fn the_dock_is_turned_off_and_on_and_remembers_its_place() {
    let mut test = playing();
    send(&mut test, Command::SetPosition(DockPosition::Left));
    send(&mut test, Command::SetLoopSeconds(7));
    send(&mut test, Command::Disable);
    test.says("CK3 game dock disabled.");
    let prefs = DockPreferences::load(&test.s().data_dir).unwrap();
    assert_eq!((prefs.enabled, prefs.position), (false, DockPosition::Left));
    assert_eq!(test.s().settings.loop_search_seconds, 7);
    test.menu("View", "CK3 game dock: Off");
    test.says("CK3 game dock enabled.");
}

#[test]
fn the_link_to_the_game_waits_for_an_answer() {
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        DockPreferences::default().save(data_dir).unwrap();
    })
    .opened();
    assert!(matches!(test.s().dialog, Some(Dialog::LiveLinkConsent)));
    assert_eq!(test.s().dock.shown.link, None);
    test.press(Key::Escape);
    test.ctrl('n');
    assert!(matches!(test.s().dialog, Some(Dialog::LiveLinkConsent)));
    test.click("live-link-decline");
    test.says("Live Game Link will stay off.");
    let prefs = DockPreferences::load(&test.s().data_dir).unwrap();
    assert_eq!(prefs.live_link, LinkChoice::Declined);
    test.menu("File", "Live Game Link: Off");
    test.says("Live Game Link enabled.");
    assert!(test.s().dock.shown.link.is_some());
}

#[test]
fn turning_the_link_off_keeps_a_draft() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    send(&mut test, Command::UndoApply);
    fails(&mut test, "expired");
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    assert_eq!(
        panel(&test),
        Panel::Compact,
        "an error of the link goes with it"
    );

    test.rt.update(|s, tx| s.toggle_live_link(tx));
    send(&mut test, Command::QuickAdd);
    test.clipboard(&ClipboardContent::new(dna()));
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    assert!(matches!(panel(&test), Panel::Draft { .. }));
}

#[test]
fn a_setting_that_cannot_be_saved_does_not_change() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut test = playing();
    let file = test.s().data_dir.join("ui-settings.json");
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .unwrap();
    send(&mut test, Command::Disable);
    assert!(test.s().toast.is_some());
    assert!(test.s().dock.is_enabled());
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    assert!(!test.s().dock.link_enabled());
    drop(holder);
    send(&mut test, Command::Disable);
    assert!(!test.s().dock.is_enabled());
}

#[test]
fn a_late_portrait_does_not_prevent_undo() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    test.rt.update(|s, _| {
        s.collections[0].characters[3].modified = Some(5);
        s.note_draft_portrait();
    });
    send(&mut test, Command::Undo);
    test.until("the character is gone", |s| {
        s.collections[0].characters.len() == 3
    });
}

#[test]
fn a_game_that_cannot_be_captured_leads_back_to_the_list() {
    use crate::capture_window::{CaptureWindow, Choice, Stage};
    let mut test = Test::open(&court());
    test.rt.update(|s, _| {
        let mut window = CaptureWindow::new("a".into(), 2);
        window.stage = Stage::Choosing;
        window.choices = vec![Choice {
            window: capture::GameWindow {
                hwnd: NO_WINDOW,
                title: "Crusader Kings III".into(),
            },
            picture: rune::Pixels::new(),
        }];
        s.dialog = Some(Dialog::Capture(Box::new(window)));
    });
    test.frames();
    test.click("capture-game-0");
    test.until("the capture failed", |s| s.live.is_none());
    let Some(Dialog::Capture(window)) = &test.s().dialog else {
        panic!("the window is closed");
    };
    assert!(matches!(window.stage, Stage::Choosing));
    assert!(window.problem.is_some());
    assert!(test.shows("capture-game-0") && test.shows("capture-refresh"));
}
