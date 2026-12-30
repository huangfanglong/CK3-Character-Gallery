//! Menus, panels, cards and dialogs without the mouse.

use rune::Key;

use super::*;
use crate::gallery::{ColorField, Dialog, Popup, Source, View};

impl Test {
    /// The key of the element that has the keyboard.
    fn focused(&mut self) -> String {
        let (sender, answer) = std::sync::mpsc::channel();
        self.rt.update(move |_, tx| {
            let key = tx.focused().map(|key| key.to_string());
            sender.send(key.unwrap_or_default()).unwrap();
        });
        answer.recv().unwrap()
    }

    fn focus(&mut self, key: &'static str) {
        self.rt.update(move |_, tx| tx.focus(key, true));
        self.frames();
        assert_eq!(self.focused(), key);
    }

    fn ctrl_shift(&mut self, letter: char) {
        self.rt.key(KeyEvent {
            key: Key::Command(letter),
            mods: Mods {
                shift: true,
                ..CTRL
            },
        });
        self.frames();
    }
}

#[test]
fn menus_open_with_the_keyboard_and_give_it_back() {
    let mut test = Test::open(&court());
    for name in ["menu-File", "menu-Edit", "menu-View", "menu-Help"] {
        test.focus(name);
        test.press(Key::Enter);
        assert_eq!(test.focused(), "menu-row-0");
        test.press(Key::Down);
        assert_ne!(test.focused(), "menu-row-0");
        test.press(Key::Escape);
        assert_eq!(
            (test.s().popup.is_none(), test.focused().as_str()),
            (true, name)
        );
    }

    test.focus("menu-View");
    test.press(Key::Enter);
    test.press(Key::Down);
    test.press(Key::Enter);
    assert_eq!(test.s().view, View::Compact);
    assert_eq!(test.focused(), "menu-View");

    test.focus("menu-Edit");
    test.press(Key::Enter);
    test.rt.click_by_role("menuitem", "Find a character");
    test.frames();
    test.write("zoe");
    assert_eq!(test.names(), ["Zoe"]);
}

#[test]
fn the_menu_key_opens_the_menu_of_a_record() {
    let mut test = Test::open(&court());
    for view in [View::Cards, View::Table] {
        test.rt.state.view = view;
        test.frames();
        test.focus("card-a");
        test.press(Key::ContextMenu);
        assert_eq!(test.focused(), "context-manage");
        let rows = test.rt.elements();
        let first = rows.iter().find(|row| row.focused).unwrap();
        assert!(first.focus_visible, "one sees which row it is");
        test.press(Key::Down);
        assert_eq!(test.focused(), "context-appearance");
        test.press(Key::Escape);
        assert_eq!(
            (test.s().popup.is_none(), test.focused().as_str()),
            (true, "card-a")
        );
    }
    test.press(Key::ContextMenu);
    test.press(Key::Down);
    test.press(Key::Down);
    test.press(Key::Enter);
    assert!(test.s().is_favorite("a"));
    assert_eq!(test.focused(), "card-a");

    test.focus("collection-Wessex");
    test.press(Key::ContextMenu);
    assert_eq!(test.focused(), "context-rename");
    test.press(Key::Enter);
    test.press(Key::Escape);
    assert_eq!(test.focused(), "collection-Wessex");
}

#[test]
fn a_right_click_can_be_continued_with_the_keyboard() {
    let mut test = Test::open(&court());
    test.right_click("card-z");
    test.press(Key::Up);
    test.press(Key::Enter);
    assert!(matches!(test.s().dialog, Some(Dialog::DeleteCharacter)));

    let mut test = Test::open(&court());
    test.ctrl_click("card-a");
    test.right_click("card-a");
    assert_eq!(test.focused(), "context-transfer");
    test.click("card-m");
    assert!(test.s().popup.is_none());
}

#[test]
fn a_click_beside_a_menu_takes_the_keyboard_along() {
    let mut test = Test::open(&court());
    test.click("menu-File");
    test.press(Key::Down);
    assert_eq!(test.focused(), "menu-row-1");
    test.click("search");
    test.write("zoe");
    assert_eq!(
        (test.s().popup.is_none(), test.names()),
        (true, vec!["Zoe".to_owned()])
    );
}

#[test]
fn filters_are_set_with_the_keyboard() {
    let mut test = Test::open(&court());
    test.focus("filter-button");
    test.press(Key::Enter);
    assert_eq!(test.focused(), "dna-All");
    test.press(Key::Tab);
    test.press(Key::Enter);
    assert_eq!(test.names(), ["Matilda"]);
    assert_eq!(test.s().popup, Some(Popup::Filters), "it stays open");
    test.press(Key::Escape);
    assert_eq!(test.focused(), "filter-button");
}

#[test]
fn the_buttons_on_a_card_are_reached_with_the_keyboard() {
    let mut test = Test::open(&court());
    test.focus("card-a");
    test.press(Key::Tab);
    assert_eq!(test.focused(), "favorite");
    test.press(Key::Enter);
    assert!(test.s().is_favorite("a"));
    test.press(Key::Tab);
    assert_eq!(test.focused(), "more");
    test.press(Key::Enter);
    assert!(matches!(&test.s().dialog, Some(Dialog::Manage { character, .. }) if character == "a"));
}

fn picture() -> Source {
    Source::Still {
        rgba: vec![200; 900 * 600 * 4].into(),
        width: 900,
        height: 600,
    }
}

#[test]
fn enter_never_throws_away_what_a_dialog_shows() {
    let mut test = Test::open(&court());
    test.rt.update(|s, _| s.start_crop(picture(), "m".into()));
    test.frames();
    test.press(Key::Right);
    let Some(Dialog::Crop(crop)) = &test.s().dialog else {
        panic!("the picture is gone")
    };
    assert_eq!(crop.zoom, 1.05, "the arrow keys zoom");
    test.press(Key::Enter);
    test.says("Clipboard portrait added.");

    test.click("card-a");
    test.rt.update(|s, _| s.customize_appearance());
    test.frames();
    test.press(Key::Enter);
    assert!(matches!(test.s().dialog, Some(Dialog::Appearance(_))));
}

#[test]
fn colors_are_mixed_with_the_keyboard() {
    let mut test = Test::open(&court());
    test.click("card-a");
    test.rt.update(|s, _| s.customize_appearance());
    test.frames();
    test.click("custom-Name color");
    let color = |test: &Test| match &test.s().dialog {
        Some(Dialog::Appearance(edited)) => edited.color(ColorField::Name),
        _ => panic!("the dialog is closed"),
    };
    assert_eq!(color(&test), None);
    test.focus("mix-plane");
    test.press(Key::Down);
    let darker = color(&test).unwrap();
    assert!(darker[0] < 0xeb && darker[2] < 0xdc, "{darker:?}");
    test.press(Key::Right);
    let stronger = color(&test).unwrap();
    assert!(
        stronger[0] == darker[0] && stronger[2] < darker[2],
        "{stronger:?}"
    );
    let spoken = format!("{:?}", test.rt.accessibility_tree());
    assert!(spoken.contains("%, brightness "), "it says where it is");
    test.focus("mix-hue");
    test.press(Key::Right);
    assert_ne!(color(&test), Some(stronger));
}

#[test]
fn dna_edits_are_undone_wherever_the_keyboard_is() {
    let mut test = Test::open(&court());
    test.click("card-z");
    test.ctrl('v');
    test.clipboard(&ClipboardContent::new(dna()));
    test.press(Key::Enter);
    assert_eq!(test.focused(), "save-dna", "Enter saves pasted DNA");
    let text = |test: &Test| match &test.s().dialog {
        Some(Dialog::Dna { text, .. }) => text.text.to_string(),
        _ => panic!("the workbench is closed"),
    };
    let pasted = dna().trim().to_owned();
    assert_eq!(text(&test), pasted);
    test.ctrl('z');
    assert_eq!(text(&test), "abc");
    test.ctrl('y');
    assert_eq!(text(&test), pasted);
    test.ctrl('z');
    test.ctrl_shift('z');
    assert_eq!(text(&test), pasted);

    test.click("dna-editor");
    test.ctrl('z');
    assert_eq!(text(&test), "abc", "the editor does it once, not twice");
    test.press(Key::Escape);
    test.press(Key::Escape);
    test.menu("Edit", "Undo DNA edit");
    test.says("while you edit DNA");
}

#[test]
fn every_dialog_fits_into_the_smallest_window() {
    let mut test = Test::open(&court()).in_smallest_window();
    test.click("card-a");
    type Open = fn(&mut Gallery, &mut rune::Tx);
    /* The last thing between the heading and the buttons, and the button that finishes. */
    let dialogs: [(Option<&'static str>, &str, Open); 6] = [
        (Some("crop-zoom"), "dialog-confirm", |s, _| {
            s.start_crop(picture(), "a".into())
        }),
        (Some("mix-hue"), "dialog-confirm", |s, _| {
            s.customize_appearance();
            if let Some(Dialog::Appearance(edited)) = &mut s.dialog {
                edited.toggle_mixing(ColorField::Glow);
            }
        }),
        (Some("dna-editor"), "save-dna", |s, _| {
            s.open_workbench(None)
        }),
        (Some("note-editor"), "save-note", |s, tx| s.edit_notes(tx)),
        (None, "dialog-confirm", |s, _| {
            s.dialog = Some(Dialog::Licenses)
        }),
        (None, "dialog-confirm", |s, _| {
            s.dialog = Some(Dialog::DockGuide)
        }),
    ];
    for (content, last, open) in dialogs {
        test.rt.update(open);
        test.frames();
        for scrolled in [false, true] {
            if let Some(content) = content.filter(|_| scrolled) {
                test.can_be_seen(content);
                let y = |key: &str| test.rt.find(key).unwrap().1;
                let (above, below) = (y("dialog-close") + 16.0, y(last) - 26.0);
                let y = y(content);
                assert!((above..below).contains(&y), "{content} is covered at {y}");
            }
            test.is_seen("dialog-close");
            test.is_seen(last);
        }
        test.click(last);
        test.rt.update(|s, _| s.dialog = None);
        test.frames();
    }
}

#[test]
fn a_crop_is_made_in_the_smallest_window_without_scrolling() {
    let mut test = Test::open(&court()).in_smallest_window();
    test.rt.update(|s, _| s.start_crop(picture(), "a".into()));
    test.frames();
    let place = |test: &Test, key: &str| test.rt.find(key).unwrap();
    let (zoom, confirm) = (place(&test, "crop-zoom"), place(&test, "dialog-confirm"));
    assert!(zoom.1 + 30.0 < confirm.1, "{zoom:?} is above {confirm:?}");
    assert_eq!(test.focused(), "crop-zoom");
    test.click("crop-zoom");
    let Some(Dialog::Crop(crop)) = &test.s().dialog else {
        panic!("the picture is gone")
    };
    assert_eq!(crop.zoom, 2.0, "a click in the middle of the slider");

    /* The square is smaller here, and the picture still follows the pointer. */
    let (before, (x, y)) = (place(&test, "crop-picture"), place(&test, "crop-stage"));
    test.rt.pointer_move(x, y);
    test.rt.pointer_down(x, y);
    test.rt.pointer_move(x + 30.0, y);
    test.rt.pointer_up(x + 30.0, y);
    test.frames();
    let after = place(&test, "crop-picture");
    assert!((after.0 - before.0 - 30.0).abs() < 0.6 && after.1 == before.1);
}
