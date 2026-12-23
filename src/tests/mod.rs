//! Drives the whole gallery through its real interface, without a window and with an archive of
//! its own in a temporary folder.

mod collections;
mod keyboard;
mod library;
mod portraits;
mod records;
mod safety;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use archive::{Character, Collection, DockPreferences, LiveLink};
use rune::{ClipboardContent, ClipboardReadKind, Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};

use crate::gallery::{ArchiveState, Gallery};

/// 24 genes, which is what the dock and the link accept.
pub fn dna() -> String {
    let genes = (0..24).map(|n| format!("\tgene_{n}={{ \"gene_{n}_a\" {n} \"gene_{n}_b\" 7 }}\n"));
    format!("genes={{\n{}}}", genes.collect::<String>())
}

pub fn character(id: &str, name: &str, time: i64) -> Character {
    let time = Some(time);
    Character {
        id: id.into(),
        name: name.into(),
        created: time,
        modified: time,
        ..Default::default()
    }
}

pub fn collection(name: &str, characters: Vec<Character>) -> Collection {
    Collection {
        characters,
        ..Collection::new(name)
    }
}

/// Three characters in one collection and one in another.
pub fn court() -> Vec<Collection> {
    let astrid = Character {
        title: "Queen of Norway".into(),
        dna: dna(),
        tags: vec!["norse".into(), "ruler".into()],
        note: "#norse #ruler".into(),
        ..character("a", "Astrid", 3000)
    };
    let zoe = Character {
        dna: "abc".into(),
        ..character("z", "Zoe", 2000)
    };
    vec![
        collection("Court", vec![zoe, astrid, character("m", "Matilda", 1000)]),
        collection("Wessex", vec![character("e", "Edith", 4000)]),
    ]
}

pub struct Test {
    pub rt: Runtime<Gallery>,
    pub folder: PathBuf,
}

impl Test {
    /// Opens a gallery with this archive.
    pub fn open(collections: &[Collection]) -> Test {
        let test = Test::unopened(|data_dir| {
            archive::save(data_dir, collections).unwrap();
        });
        test.opened()
    }

    /// Prepares the folder of the archive before the gallery starts.
    pub fn unopened(prepare: impl FnOnce(&Path)) -> Test {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("ck3-gallery-test-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let data_dir = folder.join("character_gallery_data");
        fs::create_dir_all(&data_dir).unwrap();
        let answered = DockPreferences {
            live_link: LiveLink::Declined,
            ..Default::default()
        };
        answered.save(&data_dir).unwrap();
        prepare(&data_dir);
        let rt =
            crate::app(data_dir, crate::SIZE).headless_runtime(crate::SIZE, Env::new(false, 1.0));
        Test { rt, folder }
    }

    /// Opens the same archive again in the smallest window that the gallery can have.
    pub fn in_smallest_window(mut self) -> Test {
        let app = crate::app(self.s().data_dir.clone(), crate::MIN_SIZE);
        self.rt = app.headless_runtime(crate::MIN_SIZE, Env::new(false, 1.0));
        self.opened()
    }

    /// Whether one can scroll to this element, and it is below the title bar then.
    #[track_caller]
    pub fn can_be_seen(&mut self, key: &'static str) {
        self.rt.update(move |_, tx| tx.scroll_into_view(key));
        self.frames();
        self.is_seen(key);
    }

    /// Whether this element is below the title bar in the smallest window.
    #[track_caller]
    pub fn is_seen(&self, key: &str) {
        let (_, y) = self.rt.find(key).expect("there is such an element");
        let visible = crate::ui::TITLE_BAR + 16.0..crate::MIN_SIZE.1 - 16.0;
        assert!(visible.contains(&y), "{key} is at {y}");
    }

    pub fn opened(mut self) -> Test {
        self.until("the archive is open", |s| {
            s.archive != ArchiveState::Opening
        });
        self
    }

    pub fn s(&self) -> &Gallery {
        &self.rt.state
    }

    pub fn frames(&mut self) {
        for _ in 0..40 {
            self.rt.frame(1.0 / 60.0);
        }
    }

    /// Lets background work finish. It takes real time, unlike the frames.
    #[track_caller]
    pub fn until(&mut self, what: &str, done: impl Fn(&Gallery) -> bool) {
        let start = Instant::now();
        loop {
            self.rt.frame(1.0 / 60.0);
            if done(&self.rt.state) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "waited in vain until {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frames();
    }

    /// Waits for a message to the user.
    #[track_caller]
    pub fn says(&mut self, words: &str) {
        self.until(&format!("the gallery says \"{words}\""), |s| {
            s.toast
                .as_ref()
                .is_some_and(|toast| toast.message.contains(words))
        });
        self.rt.state.toast = None;
    }

    #[track_caller]
    pub fn click(&mut self, key: &str) {
        assert!(self.shows(key), "there is no \"{key}\" to click");
        self.rt.click(key);
        self.frames();
    }

    pub fn shows(&self, key: &str) -> bool {
        self.rt.find(key).is_some()
    }

    #[track_caller]
    pub fn right_click(&mut self, key: &str) {
        let (x, y) = self
            .rt
            .find(key)
            .unwrap_or_else(|| panic!("there is no \"{key}\""));
        self.rt.pointer_move(x, y);
        self.rt.secondary_down(x, y);
        self.rt.secondary_up(x, y);
        self.frames();
    }

    #[track_caller]
    pub fn ctrl_click(&mut self, key: &str) {
        self.rt.physical_input(PhysicalInput::Modifiers(CTRL));
        self.click(key);
        self.rt
            .physical_input(PhysicalInput::Modifiers(Mods::default()));
    }

    pub fn press(&mut self, key: Key) {
        self.rt.key(KeyEvent::from(key));
        self.frames();
    }

    pub fn ctrl(&mut self, letter: char) {
        self.rt.key(KeyEvent {
            key: Key::Command(letter),
            mods: CTRL,
        });
        self.frames();
    }

    /// Types over what is selected or behind the caret.
    pub fn write(&mut self, words: &str) {
        for letter in words.chars() {
            self.rt.key(KeyEvent::from(Key::Text(letter.to_string())));
        }
        self.frames();
    }

    /// Chooses an entry of the title bar's menus.
    #[track_caller]
    pub fn menu(&mut self, menu: &str, entry: &str) {
        self.click(&format!("menu-{menu}"));
        self.rt.click_by_role("menuitem", entry);
        self.frames();
    }

    /// Answers what the gallery wants to know from the clipboard.
    pub fn clipboard(&mut self, content: &ClipboardContent) {
        self.clipboard_with(content, None);
    }

    /// The same for a copied moving picture, which stands beside a still one.
    pub fn clipboard_with(&mut self, content: &ClipboardContent, gif: Option<&[u8]>) {
        for _ in 0..4 {
            for request in self.rt.take_clipboard_read_requests() {
                let id = request.id;
                match request.kind {
                    ClipboardReadKind::Formats => {
                        let formats = gif.iter().map(|_| "image/gif".to_owned());
                        self.rt.complete_clipboard_formats(id, formats.collect());
                    }
                    ClipboardReadKind::Format { mime } => {
                        assert_eq!(mime, "image/gif");
                        self.rt
                            .complete_clipboard_format_read(id, gif.map(<[u8]>::to_vec));
                    }
                    _ => {
                        self.rt.complete_clipboard_read(id, content.clone());
                    }
                }
            }
            self.rt.frame(1.0 / 60.0);
        }
        self.frames();
    }

    /// The archive as it is on the disk.
    pub fn saved(&self) -> Vec<Collection> {
        archive::open(&self.s().data_dir).unwrap().collections
    }

    pub fn names(&self) -> Vec<String> {
        self.s()
            .visible()
            .into_iter()
            .map(|place| self.s().at(place).name.clone())
            .collect()
    }

    /// Makes every save fail, or work again: Windows cannot replace a folder with a file.
    pub fn break_saving(&self, broken: bool) {
        let blocker = self.s().data_dir.join("galleries.json.tmp");
        if broken {
            fs::create_dir_all(blocker.join("full")).unwrap();
        } else {
            fs::remove_dir_all(blocker).unwrap();
        }
    }
}

const CTRL: Mods = Mods {
    cmd: true,
    ctrl: true,
    shift: false,
    alt: false,
    logo: false,
};

/// The release page shows this section of the changelog.
#[test]
fn the_changelog_describes_this_version() {
    let changelog = include_str!("../../CHANGELOG.md");
    let title = format!("{}]", env!("CARGO_PKG_VERSION"));
    let mut sections = changelog.split("\n## [");
    let section = sections.find(|section| section.starts_with(&title));
    let section = section.expect("CHANGELOG.md has a section about this version");
    assert!(
        section.lines().any(|line| line.starts_with("- ")),
        "the section is empty"
    );
}

impl Drop for Test {
    fn drop(&mut self) {
        self.rt.state.saver.finish(Duration::from_secs(5));
        let _ = fs::remove_dir_all(&self.folder);
    }
}
