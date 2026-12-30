//! The dock with its real buttons and fields, next to a gallery that carries out what they ask.

use rune::{App, AppSpec, ClipboardContent, Env, Key, KeyEvent, Runtime};

use super::*;
use crate::dock::FRONT_LIMIT;
use crate::dock::tests::playing;
use crate::tests::{Test, dna};

struct Screen {
    test: Test,
    dock: Runtime<DockView>,
    /// How far the dock's window reaches above the game.
    lift: f32,
}

impl Screen {
    fn new() -> Screen {
        Screen::lifted(0.0)
    }

    fn lifted(lift: f32) -> Screen {
        let mut test = playing();
        test.rt.update(|s, _| {
            s.dock.clipboard = Default::default();
            s.dock.clipboard.dna = Some(dna());
            s.publish_dock();
        });
        let gallery = test.s().app.clone();
        let spec = AppSpec::<DockView> {
            fonts: &[FONT],
            families: FAMILIES,
            poll: Some(poll),
            ..AppSpec::without_init("dock", (704.0, 480.0), dock_view)
        };
        let dock = App::new(spec).init(move || DockView::new(gallery));
        let dock = dock.headless_runtime((704.0, 480.0 + lift), Env::new(false, 1.0));
        let mut screen = Screen { test, dock, lift };
        screen.settle();
        screen
    }

    /// Lets both sides answer each other.
    fn settle(&mut self) {
        for _ in 0..3 {
            self.test.frames();
            let (state, lift) = (self.test.s().dock.shown.clone(), self.lift);
            self.dock
                .update(move |view, tx| view.receive(state, 1920.0, lift, tx));
            for _ in 0..30 {
                self.dock.frame(1.0 / 60.0);
            }
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Panel) -> bool) {
        self.test.until(what, |s| done(&s.dock.shown.panel));
        self.settle();
    }

    /// Shows this state for a while, without asking the gallery.
    fn show(&mut self, state: DockState, seconds: f64) {
        let lift = self.lift;
        self.dock
            .update(move |view, tx| view.receive(state, 1920.0, lift, tx));
        self.wait(seconds);
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds * 60.0).round() as u32 {
            self.dock.frame(1.0 / 60.0);
        }
    }

    /// Clicks on a round button of an unfolded dock that shows this state.
    fn click_round(&mut self, key: &str, state: DockState) {
        self.point_at(352.0, 3.0);
        self.show(state, 0.5);
        self.tap(key);
    }

    /// Clicks without waiting for what the gallery says.
    fn tap(&mut self, key: &str) {
        let (x, y) = self.dock.find(key).unwrap();
        self.dock.pointer_move(x, y);
        self.wait(0.1);
        self.dock.pointer_down(x, y);
        self.dock.frame(1.0 / 60.0);
        self.dock.pointer_up(x, y);
        self.dock.frame(1.0 / 60.0);
    }

    fn point_at(&mut self, x: f32, y: f32) {
        self.dock.pointer_move(x, y);
        self.settle();
    }

    #[track_caller]
    fn click(&mut self, key: &str) {
        let Some((x, y)) = self.dock.find(key) else {
            panic!("the dock has no \"{key}\"");
        };
        self.click_at(x, y);
    }

    fn click_at(&mut self, x: f32, y: f32) {
        self.dock.pointer_move(x, y);
        self.dock.pointer_down(x, y);
        self.dock.frame(1.0 / 60.0);
        self.dock.pointer_up(x, y);
        self.settle();
    }

    fn press(&mut self, key: Key) {
        self.dock.key(KeyEvent::from(key));
        self.settle();
    }

    fn write(&mut self, words: &str) {
        for letter in words.chars() {
            self.dock.key(KeyEvent::from(Key::Text(letter.to_string())));
        }
        self.settle();
    }

    /// A draft with the keyboard in its name field.
    fn draft() -> Screen {
        let mut screen = Screen::new();
        screen.point_at(352.0, 3.0);
        screen.click("quick-add");
        screen.test.clipboard(&ClipboardContent::new(dna()));
        screen.until("the draft is open", |panel| {
            matches!(panel, Panel::Draft { .. })
        });
        assert!(screen.has_keyboard());
        screen
    }

    /// Where the dock is, measured from the top left corner of its window's visible part.
    fn outline(&self) -> Vec<[f32; 4]> {
        self.test.s().dock.outline.clone()
    }

    /// Both sides have to agree about it.
    #[track_caller]
    fn has_keyboard(&self) -> bool {
        let editing = self.dock.state.editing;
        assert_eq!(self.test.s().dock.editing.is_some(), editing);
        editing
    }
}

#[test]
fn the_dock_unfolds_under_the_pointer_and_folds_again() {
    let mut screen = Screen::new();
    assert!(screen.dock.find("quick-add").is_none());
    screen.point_at(352.0, 7.0);
    assert!(screen.dock.find("quick-add").is_some());
    screen.point_at(352.0, 300.0);
    assert!(screen.dock.find("quick-add").is_none());
    assert!(!screen.has_keyboard());
}

#[test]
fn a_character_is_named_and_saved_in_the_dock() {
    let mut screen = Screen::draft();
    screen.write("Ragnhild");
    screen.click("save-dna");
    screen.until("the character is saved", |panel| {
        matches!(panel, Panel::Success { .. })
    });
    assert!(!screen.has_keyboard());
    assert_eq!(screen.test.saved()[0].characters[3].name, "Ragnhild");
    screen.click("done");
    screen.until("the panel is closed", |panel| *panel == Panel::Compact);
}

#[test]
fn enter_saves_and_continues_with_the_portrait() {
    let mut screen = Screen::draft();
    screen.write("Ragnhild");
    screen.press(Key::Enter);
    screen.until("the frame is shown", |panel| {
        matches!(panel, Panel::Framing { .. })
    });
    assert!(!screen.has_keyboard());
}

#[test]
fn escape_closes_the_draft_and_returns_the_keyboard() {
    let mut screen = Screen::draft();
    screen.write("Rag");
    screen.press(Key::Escape);
    screen.until("the draft is closed", |panel| *panel == Panel::Compact);
    assert!(!screen.has_keyboard());
    assert_eq!(screen.test.s().collections[0].characters.len(), 3);
}

#[test]
fn a_click_beside_the_field_returns_the_keyboard_but_keeps_the_draft() {
    let mut screen = Screen::draft();
    screen.write("Rag");
    screen.click_at(352.0, 62.0);
    assert!(!screen.has_keyboard());
    screen.click("draft-name");
    assert!(screen.has_keyboard());
    screen.press(Key::End);
    screen.write("nhild");
    screen.click("save-dna");
    screen.until("the character is saved", |panel| {
        matches!(panel, Panel::Success { .. })
    });
    assert_eq!(screen.test.saved()[0].characters[3].name, "Ragnhild");
}

#[test]
fn a_destination_is_found_and_chosen() {
    let mut screen = Screen::draft();
    screen.click("draft-destination");
    screen.click("collection-filter");
    screen.write("wess");
    assert!(screen.dock.find("choose-Court").is_none());
    screen.press(Key::Escape);
    assert!(
        screen.dock.find("choose-Wessex").is_none(),
        "Escape only closes the list"
    );
    assert!(!screen.has_keyboard());
    screen.click("draft-destination");
    screen.click("choose-Wessex");
    screen.click("save-dna");
    screen.until("the character is saved", |panel| {
        matches!(panel, Panel::Success { .. })
    });
    assert_eq!(screen.test.saved()[1].characters.len(), 2);
}

#[test]
fn losing_the_keyboard_to_another_program_keeps_what_was_typed() {
    let mut screen = Screen::draft();
    screen.dock.window_focus(true);
    screen.write("Ragnhild");
    screen.test.rt.update(|s, tx| s.game_changed(None, tx));
    screen.dock.window_focus(false);
    screen.settle();
    /* No window is in front in a test, so the gallery waits as long as it can. */
    screen.test.rt.frame(FRONT_LIMIT);
    assert!(!screen.has_keyboard());
    assert_eq!(screen.dock.state.name.text.to_string(), "Ragnhild");
    assert!(matches!(
        screen.test.s().dock.shown.panel,
        Panel::Draft { .. }
    ));
}

#[test]
fn an_import_leaves_the_keyboard_with_the_game() {
    let mut screen = Screen::new();
    screen
        .test
        .rt
        .update(|s, _| s.open_draft(dna(), "Eleanor".into(), true));
    screen.test.rt.update(|s, _| s.publish_dock());
    screen.settle();
    assert_eq!(screen.dock.state.name.text.to_string(), "Eleanor");
    assert!(!screen.has_keyboard());
    screen.click("draft-name");
    assert!(screen.has_keyboard());
}

#[test]
fn a_closed_list_or_menu_does_not_keep_the_keyboard() {
    let mut screen = Screen::new();
    screen.point_at(352.0, 7.0);
    screen.click("destination");
    assert!(screen.has_keyboard(), "for the search in the list");
    screen.click("destination");
    assert!(!screen.has_keyboard());
    assert!(screen.dock.find("collection-filter").is_none());

    let mut screen = Screen::draft();
    screen.click("dock-menu");
    assert!(!screen.has_keyboard());
    assert!(screen.dock.find("position-Left").is_some());
    screen.click_at(352.0, 62.0);
    assert!(
        screen.dock.find("position-Left").is_none(),
        "a click beside the menu closes it"
    );
}

#[test]
fn the_gallery_knows_where_the_dock_is() {
    let mut screen = Screen::new();
    assert_eq!(screen.outline(), [[211.0, 0.0, 282.0, 9.0]]);
    screen.point_at(352.0, 7.0);
    assert_eq!(screen.outline(), [[11.0, 0.0, 682.0, 49.0]]);
    screen.click("dock-menu");
    let outline = screen.outline();
    let [x, y, width, height] = outline[1];
    let (menu_x, menu_y) = screen.dock.find("dock-help").unwrap();
    assert!((x..x + width).contains(&menu_x) && (y..y + height).contains(&menu_y));
    assert!(y > 49.0 && height < 330.0, "it is no larger than the menu");

    let screen = Screen::draft();
    let [[_, _, _, height]] = screen.outline()[..] else {
        panic!("there is more than the draft");
    };
    let (_, save) = screen.dock.find("save-dna").unwrap();
    assert!((save + 17.0..save + 60.0).contains(&height));
}

/// All of the round buttons can be used. This is the number of the last change of DNA, if any.
fn linked(applied: Option<u64>) -> DockState {
    DockState {
        can_add: true,
        collection: "The Baltic Court".into(),
        link: Some(LinkState {
            target: Some("Eleanor".into()),
            source: Some("Base64 clipboard DNA".into()),
            applied: applied.map(|id| Applied {
                id,
                name: "Eleanor".into(),
                undo_until: archive::now() + 15_000,
            }),
        }),
        ..Default::default()
    }
}

fn working() -> DockState {
    DockState {
        busy: true,
        ..linked(None)
    }
}

#[test]
fn everything_fits_into_the_bar_also_with_undo() {
    let mut screen = Screen::new();
    screen.point_at(352.0, 3.0);
    let mut place_of_the_menu = |applied: Option<u64>| {
        screen.show(linked(applied), 1.0);
        assert!(screen.dock.find("apply").is_some());
        screen.dock.find("dock-menu").unwrap()
    };
    let without = place_of_the_menu(None);
    assert_eq!(place_of_the_menu(Some(0)), without);
}

#[test]
fn a_clicked_button_works_and_the_dock_lights_up_before_it_folds() {
    let mut screen = Screen::new();
    /* The clock of shaders stands still during a minute in which nothing moves. */
    screen.dock.frame_after_gap(60.0);
    screen.click_round("apply", linked(None));
    let drop = |screen: &Screen| screen.dock.state.click.as_ref().unwrap().splash.drop;
    let started = drop(&screen).unwrap().started;
    let age = screen.dock.t - started;
    assert!((0.0..0.1).contains(&age), "the drop is {age} seconds old");

    /* It goes on without the pointer, and another click changes nothing. */
    screen.show(working(), 0.3);
    screen.tap("apply");
    screen.dock.pointer_move(352.0, 300.0);
    screen.wait(2.0);
    assert!(screen.dock.find("spinner").is_some());
    assert_eq!(drop(&screen).unwrap().started, started);

    /* Undo would push the buttons aside while the dock lights up. */
    screen.show(linked(Some(1)), 1.0);
    assert!(screen.dock.find("done").is_some());
    assert!(screen.dock.find("undo-apply").is_none());
    screen.wait(0.5);
    assert!(screen.dock.find("apply").is_none(), "the dock is folded");
    screen.point_at(352.0, 3.0);
    screen.show(linked(Some(1)), 0.5);
    assert!(screen.dock.find("undo-apply").is_some());
    assert!(screen.dock.find("done").is_none());
}

#[test]
fn quick_work_waits_for_the_drop() {
    let mut screen = Screen::new();
    screen.click_round("apply", linked(None));
    screen.show(linked(Some(1)), 0.3);
    assert!(screen.dock.find("spinner").is_some());
    screen.wait(0.4);
    assert!(screen.dock.find("done").is_some());

    /* Who goes on right away keeps the dock. */
    screen.tap("import");
    assert!(screen.dock.find("done").is_none());
    assert!(screen.dock.find("undo-apply").is_some());
    screen.wait(2.0);
    assert!(screen.dock.find("import").is_some());
}

#[test]
fn a_click_is_also_answered_without_animations() {
    let mut screen = Screen::new();
    screen.dock.set_system_reduced_motion(true);
    screen.click_round("apply", linked(None));
    screen.show(working(), 0.7);
    assert!(screen.dock.find("ink").is_none());
    assert!(screen.dock.find("spinner").is_none());
    screen.show(linked(Some(1)), 0.3);
    assert!(screen.dock.find("done").is_some());
    screen.wait(1.5);
    assert!(screen.dock.find("apply").is_none(), "the dock is folded");
}

#[test]
fn what_went_wrong_is_not_celebrated() {
    let mut screen = Screen::new();
    screen.click_round("import", linked(None));
    screen.show(working(), 0.3);
    assert!(screen.dock.find("spinner").is_some());
    let failed = DockState {
        panel: Panel::Error {
            message: "CK3 did not respond in time.".into(),
            live: true,
            again: true,
        },
        ..linked(None)
    };
    screen.show(failed, 0.5);
    assert!(screen.dock.find("spinner").is_none());
    screen.wait(1.0);
    assert!(screen.dock.find("done").is_none());

    /* Also after "Try again", the dock lights up once it worked. */
    screen.show(working(), 0.3);
    screen.show(linked(Some(1)), 0.3);
    assert!(screen.dock.find("done").is_some());
}

#[test]
fn a_pointer_thrown_against_the_edge_of_the_screen_unfolds_the_dock() {
    let mut screen = Screen::lifted(500.0);
    assert_eq!(screen.outline(), [[211.0, 0.0, 282.0, 9.0]]);
    screen.point_at(352.0, 700.0);
    assert!(screen.dock.find("quick-add").is_none());
    screen.point_at(352.0, 100.0);
    assert!(screen.dock.find("quick-add").is_some());
    let (_, y) = screen.dock.find("quick-add").unwrap();
    assert!((500.0..548.0).contains(&y));
    screen.point_at(352.0, 507.0);
    assert!(screen.dock.find("quick-add").is_some());
    screen.click("dock-menu");
    let outline = screen.outline();
    assert_eq!(outline[0], [11.0, 0.0, 682.0, 49.0]);
    assert!((49.0..70.0).contains(&outline[1][1]));
    screen.point_at(352.0, 900.0);
    screen.click("dock-menu");
    screen.point_at(5.0, 100.0);
    assert!(screen.dock.find("quick-add").is_none());
}

#[test]
fn the_list_of_a_draft_closes_with_it() {
    let mut screen = Screen::draft();
    screen.click("draft-destination");
    assert!(screen.dock.find("collection-filter").is_some());
    screen
        .test
        .rt
        .update(|s, tx| s.dock_command(Command::Close, tx));
    screen.settle();
    assert!(screen.dock.find("collection-filter").is_none());
    assert!(!screen.has_keyboard());
}
