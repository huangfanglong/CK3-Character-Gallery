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

/// The program that owns the clipboard can hang.
#[test]
fn quick_add_does_not_wait_forever_for_the_clipboard() {
    let mut test = playing();
    send(&mut test, Command::QuickAdd);
    let mut unanswered = test.rt.take_clipboard_read_requests();
    send(&mut test, Command::QuickAdd);
    unanswered.extend(test.rt.take_clipboard_read_requests());
    assert_eq!(unanswered.len(), 1, "a second click asks nothing");
    test.rt.frame(8.0);
    assert!(test.s().dock.shown.busy);
    test.rt.frame(2.1);
    let error = "The clipboard did not answer in time. Nothing was added.";
    fails(&mut test, error);
    assert!(!test.s().dock.shown.busy);

    /* What comes now belongs to nothing that the user still waits for. */
    send(&mut test, Command::Close);
    send(&mut test, Command::QuickAdd);
    unanswered.extend(test.rt.take_clipboard_read_requests());
    test.rt.update(|s, tx| s.game_changed(None, tx));
    assert!(!test.s().dock.shown.busy, "the user left the game");
    for request in unanswered {
        let answer = ClipboardContent::new(dna());
        test.rt.complete_clipboard_read(request.id, answer);
        test.frames();
    }
    assert_eq!(panel(&test), Panel::Compact);
    assert!(test.s().dock.draft.is_none());
}

#[test]
fn dna_from_before_is_not_offered_while_the_clipboard_gives_no_answer() {
    let mut test = playing();
    let look = |test: &mut Test, now: f64| {
        test.rt.update(move |s, tx| s.look_at_clipboard(now, tx));
        test.rt.take_clipboard_read_requests()
    };
    let answer = |test: &mut Test, id| {
        let copied = ClipboardContent::new(dna());
        test.rt.complete_clipboard_read(id, copied);
        test.frames();
    };
    let asked = look(&mut test, 0.0);
    answer(&mut test, asked[0].id);
    assert!(test.s().dock.shown.can_add);

    /* Something else was copied. */
    test.rt.state.dock.clipboard.sequence = None;
    let asked = look(&mut test, 20.0);
    assert_eq!(asked.len(), 1);
    assert!(look(&mut test, 29.0).is_empty(), "it is asked only once");
    assert!(test.s().dock.shown.can_add, "it may only be slow");
    look(&mut test, 30.5);
    assert!(!test.s().dock.shown.can_add);
    answer(&mut test, asked[0].id);
    assert!(test.s().dock.shown.can_add, "nothing newer was copied");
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

/// Windows tells the dock that it lost the keyboard before the monitor knows who has it now.
#[test]
fn a_click_into_the_game_after_typing_keeps_the_portrait_frame() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", true);
    test.until("the frame is shown", |s| {
        matches!(s.dock.shown.panel, Panel::Framing { .. })
    });
    let stop_typing = |test: &mut Test| {
        test.rt.update(|s, _| s.dock_editing(true));
        test.rt.update(|s, tx| s.game_changed(None, tx));
        test.rt.update(|s, tx| s.dock_left(tx));
        test.frames();
    };
    stop_typing(&mut test);
    test.rt.update(|s, tx| s.game_changed(game(NO_WINDOW), tx));
    test.rt.frame(FRONT_LIMIT);
    assert!(matches!(panel(&test), Panel::Framing { .. }));

    /* This time the game does not come back. */
    stop_typing(&mut test);
    test.rt.frame(FRONT_LIMIT);
    fails(&mut test, "no longer in the foreground");
    assert_eq!(court_size(&test), 4, "the character is still saved");
}

#[test]
fn only_another_window_in_front_means_that_the_game_was_left() {
    let (the_game, another) = (7, 8);
    for (front, waited, expected) in [
        (Some(the_game), 60.0, false),
        (Some(another), 0.0, true),
        (None, 0.5, false),
        (None, FRONT_LIMIT, true),
    ] {
        let left = is_left(front, the_game, waited);
        assert_eq!(left, expected, "{front:?} after {waited} seconds");
    }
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

/// Copies DNA and starts to apply it. Returns what its answer belongs to.
fn start_apply(test: &mut Test) -> u64 {
    test.rt.update(|s, tx| s.dock_command(Command::Apply, tx));
    test.clipboard(&ClipboardContent::new(dna()));
    assert!(test.s().dock.shown.busy);
    test.s().dock.link_session
}

fn aella() -> live_link::Target {
    live_link::Target {
        id: 1,
        name: "Aella".into(),
    }
}

fn applied() -> live_link::Applied {
    live_link::Applied {
        target: aella(),
        undo_until: archive::now() + 18_000,
    }
}

#[test]
fn a_second_click_on_apply_does_nothing() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    test.rt.update(|s, tx| {
        s.dock_command(Command::Apply, tx);
        s.dock_command(Command::Apply, tx);
        s.close_draft(tx);
        s.dock_command(Command::Apply, tx);
    });
    test.frames();
    assert_eq!(test.rt.take_clipboard_read_requests().len(), 1);

    /* The next one can follow as soon as the first one is finished. */
    let session = test.s().dock.link_session;
    test.rt
        .update(move |s, _| s.dna_applied(session, Ok(applied())));
    test.rt.update(|s, tx| s.dock_command(Command::Apply, tx));
    test.frames();
    assert_eq!(test.rt.take_clipboard_read_requests().len(), 1);
}

#[test]
fn turning_the_link_off_during_a_write_says_how_that_ended() {
    for turned_on_again in [false, true] {
        let mut test = playing();
        test.rt.update(|s, tx| s.toggle_live_link(tx));
        let turn_off = move |test: &mut Test| {
            test.rt.update(move |s, tx| {
                s.toggle_live_link(tx);
                if turned_on_again {
                    s.toggle_live_link(tx);
                }
            });
        };
        let session = start_apply(&mut test);
        turn_off(&mut test);
        assert!(test.s().dock.shown.busy, "the write goes on");
        test.rt
            .update(move |s, _| s.dna_applied(session, Ok(applied())));
        fails(&mut test, "turned off while it changed Aella");
        assert_eq!(test.s().dock.applied, None, "the link has forgotten it");
        send(&mut test, Command::Close);

        test.rt.update(move |s, tx| {
            if !turned_on_again {
                s.toggle_live_link(tx);
            }
            s.dock.applied = Some(Applied {
                id: 1,
                name: "Aella".into(),
                undo_until: archive::now() + 18_000,
            });
            s.dock_command(Command::UndoApply, tx);
        });
        turn_off(&mut test);
        test.rt
            .update(move |s, _| s.dna_restored(session, Ok(aella())));
        fails(&mut test, "turned off while it restored Aella");
    }
}

#[test]
fn nothing_is_written_after_the_link_was_turned_off() {
    let mut test = playing();
    test.rt.update(|s, tx| {
        s.toggle_live_link(tx);
        s.dock_command(Command::Apply, tx);
        s.toggle_live_link(tx);
        s.toggle_live_link(tx);
    });
    test.clipboard(&ClipboardContent::new(dna()));
    fails(&mut test, "Live Game Link was turned off.");
    assert!(!test.s().dock.shown.busy);
}

/// Whether the dock offers to try again what failed.
fn offers_another_try(test: &Test) -> bool {
    matches!(panel(test), Panel::Error { again: true, .. })
}

#[test]
fn the_dock_does_not_wait_forever_for_the_clipboard() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    test.rt.update(|s, tx| s.dock_command(Command::Apply, tx));
    test.rt.frame(9.0);
    assert!(test.s().dock.shown.busy);
    test.rt.frame(1.1);
    fails(
        &mut test,
        "The clipboard did not answer in time. No DNA was written.",
    );
    assert!(!test.s().dock.shown.busy && offers_another_try(&test));

    /* This answers the first request, which is too late, and the one of the second try. */
    send(&mut test, Command::RetryLink);
    test.clipboard(&ClipboardContent::new(dna()));
    test.rt.frame(11.0);
    assert_eq!(panel(&test), Panel::Compact, "the clipboard did answer");
    let session = test.s().dock.link_session;
    test.rt
        .update(move |s, _| s.dna_applied(session, Ok(applied())));
    assert!(!test.s().dock.shown.busy && test.s().dock.applied.is_some());
}

#[test]
fn an_action_that_got_stuck_is_given_up() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    let session = start_apply(&mut test);
    test.rt.update(|s, _| {
        s.dock.target = Some(aella());
        s.link_got_stuck("The final DNA state is unconfirmed.");
    });
    fails(&mut test, "unconfirmed");
    assert!(!test.s().dock.shown.busy && offers_another_try(&test));
    assert_eq!(test.s().dock.target, None, "nobody knows who is open now");
    test.rt
        .update(move |s, _| s.dna_applied(session, Ok(applied())));
    assert_eq!(test.s().dock.applied, None, "that is too late");
    send(&mut test, Command::CloseLinkError);

    /* Nobody asked for the search, so nobody has to hear about it. */
    test.rt.update(|s, _| {
        s.dock.detecting = true;
        s.link_got_stuck("CK3 did not respond in time.");
    });
    assert_eq!(panel(&test), Panel::Compact);
    assert!(!test.s().dock.detecting);
}

#[test]
fn undo_is_only_offered_again_while_it_can_work() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    let start_undo = |test: &mut Test| {
        test.rt.update(|s, tx| {
            s.dock.applied = Some(Applied {
                id: 1,
                name: "Aella".into(),
                undo_until: archive::now() + 18_000,
            });
            s.dock_command(Command::UndoApply, tx);
        });
        assert!(test.s().dock.shown.busy);
        test.s().dock.link_session
    };
    let session = start_undo(&mut test);
    test.rt
        .update(move |s, _| s.dna_restored(session, Err("The character window is closed.".into())));
    assert!(offers_another_try(&test));
    test.rt.state.dock.applied.as_mut().unwrap().undo_until = 0;
    send(&mut test, Command::RetryLink);
    fails(&mut test, "expired");
    assert!(!offers_another_try(&test));
    send(&mut test, Command::CloseLinkError);

    start_undo(&mut test);
    test.rt.update(|s, _| s.link_got_stuck("Unconfirmed."));
    assert!(!offers_another_try(&test), "the new thread cannot undo it");
}

#[test]
fn a_search_that_an_action_ended_says_nothing_about_the_character() {
    let mut test = playing();
    test.rt.update(|s, tx| s.toggle_live_link(tx));
    test.rt.state.dock.detecting = true;
    let session = test.s().dock.link_session;
    test.rt
        .update(move |s, _| s.target_found(session, 1, Ok(aella())));
    let shown = |test: &Test| test.s().dock.shown.link.as_ref().unwrap().target.clone();
    assert_eq!(shown(&test).unwrap(), "Aella");

    test.rt.state.dock.detecting = true;
    test.rt.update(|s, tx| s.dock_command(Command::Import, tx));
    test.rt
        .update(move |s, _| s.target_found(session, 1, Err("An action goes first.".into())));
    assert!(!test.s().dock.detecting);
    assert_eq!(shown(&test).unwrap(), "Aella");

    test.rt.update(move |s, _| {
        s.dock.link_work = None;
        s.target_found(session, 1, Err("CK3 did not respond in time.".into()));
    });
    assert_eq!(shown(&test), None, "a search that took too long does");
}

#[test]
fn a_new_character_names_the_collection_it_went_to() {
    let mut test = playing();
    draft(&mut test, "Ragnhild", false);
    succeeds(&mut test);
    assert_eq!(test.s().dock.shown.collection, "Court");
    test.click("collection-Wessex");
    assert_eq!(test.s().dock.shown.collection, "Court");
    send(&mut test, Command::Close);
    assert_eq!(test.s().dock.shown.collection, "Wessex");
}

/// Opens a file the way a program does that lets nobody else use it.
fn held(file: std::path::PathBuf) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    let options = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file);
    options.unwrap()
}

#[test]
fn settings_that_were_in_use_at_the_start_are_taken_over_later() {
    let mut holders = Vec::new();
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        let dock = DockPreferences {
            enabled: false,
            live_link: LinkChoice::On,
            ..Default::default()
        };
        dock.save(data_dir).unwrap();
        let gallery = archive::Settings {
            favorites: vec!["m".into()],
            ..Default::default()
        };
        gallery.save(data_dir).unwrap();
        for name in ["ui-settings.json", "gallery-settings.json"] {
            holders.push(held(data_dir.join(name)));
        }
    })
    .opened();
    assert!(!test.s().dock.has_settings(), "the dock stays away");
    assert!(!test.s().dock.link_enabled());
    assert!(!test.s().is_favorite("m"));
    assert!(
        test.s().dialog.is_none(),
        "nobody knows yet what was answered"
    );
    drop(holders);
    test.until("the dock has its settings", |s| !s.dock.is_enabled());
    test.until("the gallery has its settings", |s| s.is_favorite("m"));
    assert!(test.s().dock.link_enabled());
}

#[test]
fn the_question_about_the_link_waits_for_the_settings_and_for_other_dialogs() {
    let mut holder = None;
    let mut test = Test::unopened(|data_dir| {
        archive::save(data_dir, &court()).unwrap();
        DockPreferences::default().save(data_dir).unwrap();
        holder = Some(held(data_dir.join("ui-settings.json")));
    })
    .opened();
    assert!(test.s().dialog.is_none());
    test.ctrl('n');
    drop(holder);
    test.until("the settings are read", |s| s.dock.has_settings());
    assert!(matches!(test.s().dialog, Some(Dialog::NewCharacter { .. })));
    test.press(Key::Escape);
    assert!(matches!(test.s().dialog, Some(Dialog::LiveLinkConsent)));
    test.click("live-link-decline");
    assert!(test.s().dialog.is_none(), "it is asked only once");
}

#[test]
fn a_setting_that_cannot_be_saved_does_not_change() {
    let mut test = playing();
    let holder = held(test.s().data_dir.join("ui-settings.json"));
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
