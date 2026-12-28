use std::fs;
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;

use super::*;
use crate::image::{CHARACTER, IDLER, MENU, WINDOW};
use crate::simulation::{
    CHARACTER_OBJECT, DATA, DATABASE_OBJECT, DNA, Event, GUI_OBJECT, HANDLER_OBJECT, IDLER_OBJECT,
    RUNNING, SHOWN_IDS, SLOTS, STATICS, Simulation, State, WINDOW_OBJECT, encode_base64, vtable,
};

/// Unused memory for further objects.
const FREE: [u64; 4] = [0x700_0000, 0x710_0000, 0x720_0000, 0x730_0000];
/// Where the bytes of two genes start.
const SHAPE_0: usize = 3 * 4;
const SHAPE_19: usize = 22 * 4;

type Change = fn(&mut State);

/// A player with a running game and a link to it.
struct Player {
    simulation: Simulation,
    engine: Engine,
}

impl Player {
    fn new() -> Self {
        let simulation = Simulation::new();
        let engine = simulation.engine();
        Self { simulation, engine }
    }

    /// A build that has no static pointers to its objects.
    fn without_statics() -> Self {
        let player = Self::new();
        player.clear_statics();
        player
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.simulation.state()
    }

    /// How often the game was searched for static pointers and for objects on the heap.
    fn searches(&self) -> (usize, usize) {
        let state = self.state();
        (state.static_searches(), state.heap_searches)
    }

    fn clear_statics(&self) {
        for variable in STATICS {
            self.state().put_word(variable, 0);
        }
    }

    fn restore_statics(&self) {
        self.state().put_word(STATICS[0], IDLER_OBJECT);
        self.state().put_word(STATICS[1], DATABASE_OBJECT);
    }

    fn detect(&mut self) -> Result<Target> {
        self.engine.detect(&self.simulation.game, false, &RUNNING)
    }

    fn detect_after_return(&mut self) -> Result<Target> {
        self.engine.detect(&self.simulation.game, true, &RUNNING)
    }

    fn import(&mut self) -> Result<Import> {
        self.engine.import(&self.simulation.game, &RUNNING)
    }

    fn apply(&mut self, dna: &str) -> Result<Applied> {
        self.engine.apply(&self.simulation.game, dna, &RUNNING)
    }

    fn undo(&mut self) -> Result<Target> {
        self.engine.undo(&self.simulation.game, &RUNNING)
    }

    /// The DNA of the open character with another strength of its first shape.
    fn changed_dna(&mut self, strength: u8) -> String {
        let dna = self.import().unwrap().dna;
        let changed = format!("gene_shape_0={{ \"shape_pos\" {strength}");
        let changed = dna.replace("gene_shape_0={ \"shape_pos\" 103", &changed);
        assert_ne!(changed, dna);
        changed
    }

    /// Polls once a second until the character is found, and returns how often that took.
    fn polls_until_found(&mut self) -> usize {
        let polls = (1..60).find(|_| {
            self.simulation.pass_seconds(1);
            self.detect().is_ok()
        });
        polls.expect("the character is found")
    }
}

fn aella() -> Target {
    Target {
        id: 1,
        name: "Aella".to_owned(),
    }
}

fn problem<T>(result: Result<T>) -> String {
    result.err().expect("the request is refused").to_string()
}

#[test]
fn reads_the_open_character_and_closes_the_game_again() {
    let mut player = Player::new();
    let imported = player.import().unwrap();
    assert_eq!((imported.target, imported.gene_count), (aella(), 24));
    let start = "ruler_designer_live={\n\tgenes={\n\t\thair_color={ 0 20 30 40 }\n";
    assert!(imported.dna.starts_with(start));
    assert!(
        imported
            .dna
            .contains("\t\tgene_shape_0={ \"shape_pos\" 103 \"shape_neg\" 80 }\n")
    );
    assert_eq!(player.detect(), Ok(aella()));
    // Another reference to the same window leaves no doubt.
    player
        .state()
        .put_word(HANDLER_OBJECT + 0x38, WINDOW_OBJECT);
    assert_eq!(player.detect(), Ok(aella()));

    let state = player.state();
    assert_eq!(
        state.opened,
        [Access::Read; 4],
        "the setup, the import and both searches"
    );
    assert_eq!(
        (state.setups(), state.heap_searches, state.open_handles),
        (1, 0, 0)
    );
}

#[test]
fn only_opens_ck3() {
    let mut player = Player::new();
    let game = player.simulation.game.clone();
    let other = |pid, executable: &str| Game {
        pid,
        executable: executable.to_owned(),
    };
    for game in [
        other(0, &game.executable),
        other(42, "ck3.exe"),
        other(42, r"\\server\binaries\ck3.exe"),
        other(42, r"C:\binaries\not-ck3.exe"),
    ] {
        let refused = problem(player.engine.import(&game, &RUNNING));
        assert_eq!(refused, "Focus CK3 before using Live Game Link.");
    }
    assert!(player.state().opened.is_empty());
}

#[test]
fn refuses_an_image_that_moved() {
    let mut player = Player::new();
    player.detect().unwrap();
    let base = player.state().base;
    player.state().base = base + 0x1000;
    for _ in 0..3 {
        assert!(problem(player.detect()).contains("executable image changed"));
    }
    assert_eq!(player.state().open_handles, 0);
    player.state().base = base;
    assert_eq!(player.detect(), Ok(aella()));
}

#[test]
fn follows_objects_that_the_game_replaced() {
    let mut player = Player::new();
    player.detect().unwrap();
    for (variable, object, new) in [
        (STATICS[0], IDLER_OBJECT, FREE[0]),
        (STATICS[1], DATABASE_OBJECT, FREE[1]),
    ] {
        player.state().move_object(object, new);
        player.state().put_word(variable, new);
    }
    assert_eq!(player.detect(), Ok(aella()));
    player.state().put_word(STATICS[1], 0);
    player.state().put_word(DATA + 0x40, FREE[1]);
    assert_eq!(
        player.detect(),
        Ok(aella()),
        "the pointer itself can move too"
    );
    assert_eq!(player.state().heap_searches, 0);
}

#[test]
fn two_fields_must_agree_about_the_character() {
    let mut player = Player::new();
    player.state().put_u32(WINDOW_OBJECT + SHOWN_IDS[1], 1);
    assert_eq!(player.import().unwrap().target, aella());

    let other = FREE[0];
    player.state().add_object(other, CHARACTER);
    player.state().put_u32(other + 0x18, 2);
    player.state().put_word(SLOTS + 2 * 16 + 8, other);
    player.state().put_u32(WINDOW_OBJECT + SHOWN_IDS[1], 2);
    assert!(problem(player.import()).contains("more than one possible selected character"));

    for field in SHOWN_IDS {
        player.state().put_u32(WINDOW_OBJECT + field, 0);
    }
    assert!(problem(player.import()).contains("identity can be verified"));
    assert!(player.state().writes.is_empty());
}

#[test]
fn checks_every_step_from_the_window_to_the_dna() {
    let refused = |change: Change| {
        let mut player = Player::new();
        change(&mut player.state());
        problem(player.import())
    };
    let unverified = "identity can be verified";
    let checks: [(Change, &str); 11] = [
        (|game| game.put_u32(CHARACTER_OBJECT + 0x18, 2), unverified),
        (
            |game| game.put_word(CHARACTER_OBJECT, vtable(IDLER)),
            unverified,
        ),
        (
            |game| game.put_word(SLOTS + 16 + 8, 0x7f00_0000),
            unverified,
        ),
        (
            |game| game.put_u32(WINDOW_OBJECT + SHOWN_IDS[0], 16),
            unverified,
        ),
        (
            |game| game.set_opacity(GUI_OBJECT, 0.01),
            "character window is closed",
        ),
        (|game| game.set_opacity(GUI_OBJECT, 2.0), unverified),
        (|game| game.set_opacity(GUI_OBJECT, f32::NAN), unverified),
        (|game| game.put_word(WINDOW_OBJECT + 0x60, 0), unverified),
        (
            |game| game.put_u32(DATABASE_OBJECT + 0x2c, 0),
            "character database is unavailable",
        ),
        (
            |game| game.put_u32(CHARACTER_OBJECT + 0x168, 23),
            "(23 genes) does not match",
        ),
        (
            |game| game.put_u32(CHARACTER_OBJECT + 0x16c, 25),
            "(24 genes) does not match",
        ),
    ];
    for (index, (change, expected)) in checks.into_iter().enumerate() {
        let refused = refused(change);
        assert!(refused.contains(expected), "check {index}: {refused}");
    }
}

#[test]
fn imports_only_templates_that_the_installation_has() {
    let mut player = Player::new();
    player.state().put(DNA + SHAPE_0 as u64, &[9]);
    assert!(problem(player.import()).contains("gene_shape_0 uses an unknown template index"));
}

#[test]
fn finds_the_gui_of_the_window_only_if_there_is_one() {
    let mut player = Player::new();
    player.state().put_word(WINDOW_OBJECT + 0x60, 0);
    player.state().put_word(WINDOW_OBJECT + 0x70, GUI_OBJECT);
    player.state().put_word(WINDOW_OBJECT + 0x90, GUI_OBJECT);
    assert_eq!(player.detect(), Ok(aella()));

    let mut player = Player::new();
    player.state().add_window(FREE[0], FREE[1], 1);
    player.state().put_word(WINDOW_OBJECT + 0x60, 0);
    player.state().put_word(WINDOW_OBJECT + 0x70, GUI_OBJECT);
    player.state().put_word(WINDOW_OBJECT + 0x90, FREE[1]);
    assert!(problem(player.detect()).contains("more than one possible character-window GUI"));
}

#[test]
fn names_a_character_whatever_the_game_has_stored() {
    let mut player = Player::new();
    let long = "Aella\u{7} of the very long and winding name";
    player.state().add_block(FREE[0], 0x1000);
    player.state().put(FREE[0], long.as_bytes());
    let name = CHARACTER_OBJECT + 0x20;
    let mut store = |pointer: u64, length: u64, capacity: u64| {
        player.state().put_word(name, pointer);
        player.state().put_word(name + 16, length);
        player.state().put_word(name + 24, capacity);
        player.detect().unwrap().name
    };
    let expected = "Aella of the very long and winding name";
    assert_eq!(store(FREE[0], long.len() as u64, 47), expected);
    for (length, capacity) in [(0, 15), (121, 200), (20, 19), (20, 0x1_0001)] {
        assert_eq!(store(FREE[0], length, capacity), "Character 1");
    }
}

#[test]
fn finds_the_window_on_the_heap() {
    let mut player = Player::without_statics();
    // The game can leave a window behind that has no GUI any more.
    player.state().add_object(FREE[2], WINDOW);
    assert_eq!(player.import().unwrap().target, aella());
    assert_eq!(player.state().heap_searches, 1);

    // Two complete windows leave a doubt, even if they show the same character.
    player.state().add_window(FREE[0], FREE[1], 1);
    player.engine.reset();
    assert!(problem(player.import()).contains("more than one possible selected character"));
    assert!(player.state().writes.is_empty());
}

#[test]
fn searches_the_heap_again_for_a_replaced_window() {
    let mut player = Player::new();
    player.state().put_word(STATICS[0], 0);
    player.import().unwrap();
    let (window, gui) = (FREE[0], FREE[1]);
    player.state().put_word(WINDOW_OBJECT, 0);
    player.state().add_window(window, gui, 1);
    assert_eq!(player.import().unwrap().target, aella());
    assert_eq!(player.state().heap_searches, 2);

    player.state().set_opacity(gui, 0.0);
    for _ in 0..30 {
        player.simulation.pass_seconds(1);
        assert!(problem(player.detect()).contains("character window is closed"));
    }
    assert_eq!(
        player.state().heap_searches,
        2,
        "the poll only looks at the known windows"
    );
    player.simulation.pass_seconds(1);
    assert!(problem(player.detect()).contains("character window is closed"));
    assert_eq!(player.state().heap_searches, 3, "until the pause is over");
    player.state().set_opacity(gui, 1.0);
    assert_eq!(
        player.detect(),
        Ok(aella()),
        "the next poll notices a reopened window"
    );
    assert_eq!(player.state().heap_searches, 3);
}

/// A build can have its static pointers elsewhere. Looking for them reads all variables of the game,
/// so a poll must not do that again once the heap has led to a character.
#[test]
fn uses_the_heap_without_looking_for_statics_again() {
    let mut player = Player::without_statics();
    assert_eq!(player.polls_until_found(), 31);
    let (statics, _) = player.searches();
    for _ in 0..60 {
        player.simulation.pass_seconds(1);
        assert_eq!(player.detect(), Ok(aella()));
    }
    player.import().unwrap();
    assert_eq!(player.searches(), (statics, 1));
}

/// From the start of CK3 to an open character there is nothing to search for. In its main menu, and
/// while a save loads, CK3 even tells that no game runs.
#[test]
fn searches_nothing_until_a_game_runs() {
    let mut player = Player::without_statics();
    let wait = |player: &mut Player, seconds, expected: &str| {
        for _ in 0..seconds {
            player.simulation.pass_seconds(1);
            let refused = problem(player.detect());
            assert!(refused.contains(expected), "{refused}");
        }
    };
    wait(&mut player, 25, "waiting to retry");
    player.state().add_object(FREE[0], MENU);
    player.state().put_word(STATICS[0], FREE[0]);
    wait(&mut player, 300, "No game is running");
    assert!(problem(player.import()).contains("Load a save first"));

    let statics = player.state().static_searches();
    player.restore_statics();
    player.state().put_word(HANDLER_OBJECT + 0x30, 0);
    wait(&mut player, 25, "waiting to retry");
    player
        .state()
        .put_word(HANDLER_OBJECT + 0x30, WINDOW_OBJECT);
    assert_eq!(player.detect(), Ok(aella()), "the next poll finds it");
    assert_eq!(player.searches(), (statics + 1, 0), "only for the database");
}

/// When a game begins or ends, its objects do not all come and go at the same moment.
#[test]
fn a_missing_object_does_not_start_a_search_at_once() {
    let mut player = Player::new();
    player.state().set_opacity(GUI_OBJECT, 0.0);
    let finds_the_window = |player: &mut Player| {
        player.simulation.pass_seconds(1);
        problem(player.detect()).contains("character window is closed")
    };
    for (place, object) in [
        (STATICS[0], IDLER_OBJECT),
        (STATICS[1], DATABASE_OBJECT),
        (HANDLER_OBJECT + 0x30, WINDOW_OBJECT),
    ] {
        assert!(finds_the_window(&mut player));
        player.state().put_word(place, 0);
        for _ in 0..25 {
            assert!(!finds_the_window(&mut player));
        }
        player.state().put_word(place, object);
        assert!((0..5).any(|_| finds_the_window(&mut player)));
    }
    assert_eq!(player.state().heap_searches, 0);
}

#[test]
fn waits_longer_before_every_search_of_the_heap() {
    let mut player = Player::without_statics();
    for object in [WINDOW_OBJECT, DATABASE_OBJECT] {
        player.state().set_private(object, false);
    }
    let (mut pauses, mut seconds) = (Vec::new(), 0);
    while pauses.len() < 5 {
        let searches = player.state().heap_searches;
        assert!(player.detect().is_err());
        if player.state().heap_searches > searches {
            pauses.push(std::mem::take(&mut seconds));
        }
        player.simulation.pass_seconds(1);
        seconds += 1;
    }
    assert_eq!(pauses, [30, 60, 120, 120, 120]);
}

#[test]
fn waits_quietly_for_a_save() {
    let mut player = Player::without_statics();
    for _ in 0..30 {
        player.simulation.pass_seconds(1);
        assert!(problem(player.detect()).contains("waiting to retry"));
    }
    let (statics, heap) = player.searches();
    assert!(statics <= 14, "{statics} searches in 30 seconds");
    assert_eq!(heap, 0);
    player.restore_statics();
    let polls = player.polls_until_found();
    assert!(polls <= 5, "a loaded save is found after {polls} seconds");
}

/// After another save is loaded, the heap can still hold the old, closed window. It must not hide
/// the new one until the long pause between two searches of the heap is over.
#[test]
fn a_closed_window_does_not_hide_the_new_one() {
    for returns_to_game in [false, true] {
        let mut player = Player::without_statics();
        player.state().add_window(FREE[0], FREE[1], 1);
        player.state().set_opacity(FREE[1], 0.0);
        player.state().set_private(WINDOW_OBJECT, false);
        for second in 0..63 {
            let is_closed = problem(player.detect()).contains("character window is closed");
            assert_eq!(is_closed, second >= 30, "known since the first search");
            player.simulation.pass_seconds(1);
        }
        let (statics, heap) = player.searches();
        assert!(statics <= 26, "{statics} searches in 63 seconds");
        assert_eq!(heap, 1, "the search of the heap keeps its long pause");
        // The next search for static pointers is 2 seconds away, that of the heap 27 seconds.
        player.restore_statics();
        if returns_to_game {
            assert_eq!(player.detect_after_return(), Ok(aella()), "at once");
            assert_eq!(player.state().heap_searches, 1);
        } else {
            let polls = player.polls_until_found();
            assert!(polls <= 5, "the new window is found after {polls} seconds");
        }
    }
}

/// The setup reads and hashes all of ck3.exe. One that cannot succeed must not do that every second.
#[test]
fn pauses_longer_after_every_failed_setup() {
    let mut player = Player::new();
    player.simulation.lose_mod();
    let poll = |player: &mut Player, seconds| {
        let before = player.state().setups();
        for _ in 0..seconds {
            assert!(problem(player.detect()).contains("“lost.mod” was not found"));
            player.simulation.pass_seconds(1);
        }
        player.state().setups() - before
    };
    for pause in [5, 10, 20, 40, 60, 60, 60] {
        assert_eq!(
            poll(&mut player, pause),
            1,
            "one attempt in {pause} seconds"
        );
    }
    assert_eq!(poll(&mut player, 1), 1);
    assert_eq!(poll(&mut player, 30), 0, "the minute is not over");
    let before = player.state().setups();
    assert!(player.detect_after_return().is_err());
    assert_eq!(
        player.state().setups(),
        before + 1,
        "returning to the game tries at once"
    );
    assert_eq!(poll(&mut player, 5), 0);
    assert_eq!(
        poll(&mut player, 1),
        1,
        "and starts with the shortest pause again"
    );

    let before = player.state().setups();
    assert!(player.import().is_err());
    assert_eq!(
        player.state().setups(),
        before + 1,
        "a request of the user never waits"
    );
    player.simulation.game.pid += 1;
    assert!(player.detect().is_err());
    assert_eq!(
        player.state().setups(),
        before + 2,
        "a restarted game is a fresh start"
    );
    player.engine.reset();
    assert!(player.detect().is_err());
    assert_eq!(
        player.state().setups(),
        before + 3,
        "as is turning the link off and on"
    );

    player.simulation.find_mod();
    assert!(player.import().is_ok());
    assert_eq!(player.detect(), Ok(aella()));
    assert_eq!(player.state().open_handles, 0);
}

#[test]
fn one_passing_failure_costs_only_seconds() {
    let mut player = Player::new();
    player.simulation.lose_mod();
    assert!(player.detect().is_err());
    player.simulation.find_mod();
    let polls = player.polls_until_found();
    assert!(polls <= 5, "{polls} seconds");
}

#[test]
fn applies_dna_and_restores_it() {
    let mut player = Player::new();
    let dna = player.changed_dna(211);
    let original = player.state().dna();
    let opened = player.state().opened.len();
    let applied = player.apply(&dna).unwrap();
    assert_eq!(
        applied,
        Applied {
            target: aella(),
            undo_until: 28_000
        }
    );
    let mut expected = original.clone();
    expected[SHAPE_0 + 1] = 211;
    assert_eq!(player.state().dna(), expected);
    assert_eq!(
        player.state().opened[opened..],
        [Access::Read, Access::Write]
    );

    assert_eq!(player.detect(), Ok(aella()));
    player.simulation.pass_seconds(17);
    assert_eq!(player.undo(), Ok(aella()));
    assert_eq!(player.state().dna(), original);
    assert!(problem(player.undo()).contains("undo window has expired"));
    let state = player.state();
    assert_eq!((state.writes.len(), state.open_handles), (2, 0));
}

#[test]
fn writes_and_checks_the_same_dna_too() {
    let mut player = Player::new();
    let dna = player.import().unwrap().dna;
    let original = player.state().dna();
    player.apply(&dna).unwrap();
    assert_eq!(player.state().writes, [(DNA, original.clone())]);
    player.undo().unwrap();
    assert_eq!(player.state().dna(), original);
}

#[test]
fn applies_base64_dna() {
    let mut player = Player::new();
    let mut raw = player.state().dna();
    raw[SHAPE_0 + 1] = 211;
    player.apply(&encode_base64(&raw)).unwrap();
    assert_eq!(player.state().dna(), raw);
    player.undo().unwrap();
    let too_short = encode_base64(&raw[4..]);
    assert!(problem(player.apply(&too_short)).contains("contains 23 genes, but"));
    assert_eq!(player.state().writes.len(), 2);
}

#[test]
fn keeps_what_older_dna_does_not_say() {
    let mut player = Player::new();
    let dna = player
        .changed_dna(211)
        .replace("gene_shape_0={ \"shape_pos\"", "gene_shape_0={ \"retired\"");
    let shape_19 = dna
        .lines()
        .find(|line| line.contains("gene_shape_19="))
        .unwrap();
    let dna = dna.replace(
        shape_19,
        "\t\tretired_gene={ \"shape_pos\" 1 \"shape_pos\" 1 }",
    );
    player.state().put(DNA + SHAPE_19 as u64, &[0, 7, 1, 8]);
    player.apply(&dna).unwrap();
    let raw = player.state().dna();
    assert_eq!(raw[SHAPE_19..SHAPE_19 + 4], [0, 7, 1, 8], "a missing gene");
    assert_eq!(
        raw[SHAPE_0..SHAPE_0 + 4],
        [1, 211, 0, 80],
        "a retired template"
    );
}

#[test]
fn refuses_a_game_that_changed_before_the_write() {
    let checks: [(Change, &str); 4] = [
        (
            |game| game.put_u32(WINDOW_OBJECT + SHOWN_IDS[0], 2),
            "identity can be verified",
        ),
        (
            |game| game.set_opacity(GUI_OBJECT, 0.0),
            "character window is closed",
        ),
        (
            |game| game.put(DNA, &[99]),
            "DNA changed after the preview. No DNA was written",
        ),
        (
            |game| {
                game.move_object(DNA, FREE[0]);
                game.put_word(CHARACTER_OBJECT + 0x160, FREE[0]);
            },
            "DNA location changed. No DNA was written",
        ),
    ];
    for (change, expected) in checks {
        let mut player = Player::new();
        let dna = player.changed_dna(211);
        player.simulation.on_event(move |game, event| {
            if event == Event::Opened(Access::Write) {
                change(game);
            }
        });
        let refused = problem(player.apply(&dna));
        assert!(refused.contains(expected), "{refused}");
        assert!(player.state().writes.is_empty());
        assert!(problem(player.undo()).contains("expired"));
    }
}

#[test]
fn rolls_back_a_write_that_did_not_succeed() {
    let mut player = Player::new();
    let dna = player
        .changed_dna(211)
        .replace("hair_color={ 0 20", "hair_color={ 5 6");
    let original = player.state().dna();
    player.state().broken_writes = 1;
    assert!(problem(player.apply(&dna)).contains("the original DNA was restored"));
    assert_eq!(player.state().dna(), original);

    player.state().broken_writes = 2;
    let refused = problem(player.apply(&dna));
    assert!(
        refused.contains("rollback could not be confirmed. Do not save"),
        "{refused}"
    );
    assert!(problem(player.undo()).contains("expired"));
}

#[test]
fn reads_back_what_was_written() {
    let mut player = Player::new();
    let dna = player.changed_dna(211);
    let original = player.state().dna();
    let mut has_changed = false;
    player.simulation.on_event(move |game, event| {
        if event == Event::Written && !std::mem::replace(&mut has_changed, true) {
            game.put(DNA + 5, &[123]);
        }
    });
    assert!(problem(player.apply(&dna)).contains("the original DNA was restored"));
    assert_eq!(player.state().dna(), original);

    player.apply(&dna).unwrap();
    player.state().broken_writes = 1;
    assert!(problem(player.undo()).contains("Undo could not be verified"));
}

#[test]
fn undoes_only_its_own_last_change() {
    let mut player = Player::new();
    let dna = player.changed_dna(211);
    let other = player.changed_dna(107);
    let first = player.apply(&dna).unwrap();
    let after_first = player.state().dna();
    player.simulation.pass_seconds(1);
    let second = player.apply(&other).unwrap();
    assert_eq!(second.undo_until - first.undo_until, 1000);

    // Something newer must not be overwritten.
    let current = player.state().dna()[0];
    player.state().put(DNA, &[current + 1]);
    assert!(problem(player.undo()).contains("Undo was refused"));
    player.state().put(DNA, &[current]);
    assert_eq!(player.undo(), Ok(aella()));
    assert_eq!(player.state().dna(), after_first);
    assert!(problem(player.undo()).contains("expired"));

    player.apply(&dna).unwrap();
    player.state().move_object(DNA, FREE[0]);
    player.state().put_word(CHARACTER_OBJECT + 0x160, FREE[0]);
    assert!(problem(player.undo()).contains("DNA location changed"));

    let writes = player.state().writes.len();
    player.apply(&dna).unwrap();
    player.simulation.pass_seconds(18);
    assert!(problem(player.undo()).contains("expired"));
    player.apply(&dna).unwrap();
    player.import().unwrap();
    assert!(
        problem(player.undo()).contains("expired"),
        "an import starts something new"
    );
    assert_eq!(player.state().writes.len(), writes + 2);
}

#[test]
fn remembers_the_layout_of_a_build() {
    let mut player = Player::new();
    let file = player.simulation.cache_file();
    player.import().unwrap();
    player.engine = player.simulation.engine();
    player.import().unwrap();
    assert_eq!(player.state().setups(), 2);
    assert_eq!(player.state().layout_searches(), 1);

    let saved = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        saved.replace("\"guiOffset\": 96", "\"guiOffset\": -1"),
    )
    .unwrap();
    player.engine = player.simulation.engine();
    player.import().unwrap();
    assert_eq!(
        player.state().layout_searches(),
        2,
        "a damaged file is no answer"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);

    let mut executable = fs::read(&player.simulation.game.executable).unwrap();
    executable[2] = 1;
    player
        .simulation
        .folder
        .write("binaries/ck3.exe", executable);
    player.engine = player.simulation.engine();
    player.import().unwrap();
    assert_eq!(
        player.state().layout_searches(),
        3,
        "nor is the file of another build"
    );
}

#[test]
fn works_without_a_place_for_the_cache() {
    let mut player = Player::new();
    player
        .simulation
        .folder
        .write("settings", "a file where the folder should be");
    assert!(player.import().is_ok());
}

#[test]
fn turning_off_ends_every_step_before_the_write() {
    let events = [Event::Read, Event::Searched, Event::Opened(Access::Write)];
    for expected in events {
        let mut player = Player::new();
        let dna = player.changed_dna(211);
        player.engine.reset();
        if expected == Event::Searched {
            player.clear_statics();
            player.state().endless_heap = true;
        }
        let stop = Stop::default();
        let raised = stop.turned_off.clone();
        let mut later = 0;
        player.simulation.on_event(move |_, event| {
            later += u32::from(raised.load(Ordering::Relaxed));
            assert_eq!(later, 0, "nothing touches the game any more");
            raised.store(event == expected, Ordering::Relaxed);
        });
        let result = player.engine.apply(&player.simulation.game, &dna, &stop);
        assert_eq!(
            problem(result),
            "Live Game Link was turned off.",
            "{expected:?}"
        );
        assert!(player.state().writes.is_empty());
    }
}

#[test]
fn a_search_that_was_ended_forgets_nothing() {
    for is_opened_again in [true, false] {
        let mut player = Player::without_statics();
        player.polls_until_found();
        player.state().set_opacity(GUI_OBJECT, 0.0);
        for _ in 0..30 {
            assert!(problem(player.detect()).contains("character window is closed"));
            player.simulation.pass_seconds(1);
        }
        assert_eq!(player.searches().1, 1);
        player.state().endless_heap = true;
        let stop = Stop::default();
        let raised = stop.gives_way.clone();
        player.simulation.on_event(move |_, event| {
            raised.fetch_or(event == Event::Searched, Ordering::Relaxed);
        });
        let ended = player.engine.detect(&player.simulation.game, false, &stop);
        assert!(ended.is_err_and(|error| error.is_stopped()));
        assert_eq!(player.searches().1, 2);

        player.state().endless_heap = false;
        if is_opened_again {
            player.state().set_opacity(GUI_OBJECT, 1.0);
            assert!(player.import().is_ok());
            assert_eq!(player.searches().1, 2, "the known window is enough");
        } else {
            assert!(player.detect().is_err());
            assert_eq!(player.searches().1, 3, "the poll does not wait after it");
        }
    }
}

#[test]
fn a_setup_that_was_ended_does_not_count_as_failed() {
    let mut player = Player::new();
    let stop = Stop::default();
    stop.gives_way.store(true, Ordering::Relaxed);
    let ended = player.engine.detect(&player.simulation.game, false, &stop);
    assert!(ended.is_err_and(|error| error.is_stopped()));
    assert_eq!(player.detect(), Ok(aella()), "without a pause");
}

#[test]
fn turning_off_never_interrupts_a_write() {
    for broken_writes in [0, 1] {
        let mut player = Player::new();
        let dna = player.changed_dna(211);
        let original = player.state().dna();
        player.state().broken_writes = broken_writes;
        let stop = Stop::default();
        let raised = stop.turned_off.clone();
        player.simulation.on_event(move |_, event| {
            raised.fetch_or(event == Event::Written, Ordering::Relaxed);
        });
        let result = player.engine.apply(&player.simulation.game, &dna, &stop);
        if broken_writes == 0 {
            assert_eq!(result.unwrap().target, aella());
            assert_eq!(player.state().dna()[SHAPE_0 + 1], 211);
        } else {
            assert!(problem(result).contains("the original DNA was restored"));
            assert_eq!(player.state().dna(), original);
        }
    }
}
