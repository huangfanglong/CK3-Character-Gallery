//! The dock at the top of the running game. Its windows only draw what the gallery tells them
//! and send back what the user does, so everything is decided here, next to the archive.

mod draft;
mod frame;
mod link;
#[cfg(test)]
mod tests;
mod view;
mod window;

use std::sync::Arc;
use std::time::Duration;

use archive::{DockPosition, DockPreferences, LiveLink as LinkChoice};
use capture::{CursorGuard, Game, Guard, Monitor};
use live_link::{LiveLink, Target};
use rune::Tx;

use crate::gallery::{Dialog, Gallery};
use crate::live::{HOTKEYS, Phase, Place};
use draft::Draft;
use link::{Clipboard, LinkAction, LinkWork};
pub use view::guide;
pub use window::Surface;

/// How often the clipboard is looked at while the dock is visible.
const LOOK_INTERVAL_MS: u64 = 400;

/// How often the dock looks what is in front after it lost the keyboard, and for how many
/// seconds at most.
const FRONT_INTERVAL: Duration = Duration::from_millis(50);
const FRONT_LIMIT: f64 = 3.0;

/// Whether the user left the game, judged by the window in front. For a moment there can be none.
fn is_left(front: Option<isize>, game: isize, waited: f64) -> bool {
    front.map_or(waited >= FRONT_LIMIT, |front| front != game)
}

/// What the dock shows below its bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Panel {
    #[default]
    Compact,
    Draft {
        id: u64,
        name: String,
        imported: bool,
    },
    /// The portrait frame can be moved. The number changes with every new frame.
    Framing {
        name: String,
    },
    Capturing {
        phase: Phase,
    },
    Success {
        message: String,
        undo_until: i64,
    },
    /// `live` when it is about the link to the game, `again` when it can be tried again.
    Error {
        message: String,
        live: bool,
        again: bool,
    },
}

/// The DNA that was applied last and can still be taken back.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub id: u64,
    pub name: String,
    pub undo_until: i64,
}

/// What the link to the game can do at the moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkState {
    /// The character whose window is open in the game.
    pub target: Option<String>,
    /// What Apply would write.
    pub source: Option<String>,
    pub applied: Option<Applied>,
}

/// Everything the dock draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockState {
    pub panel: Panel,
    pub busy: bool,
    pub collections: Arc<[String]>,
    pub collection: String,
    pub position: DockPosition,
    /// Whether the clipboard holds DNA to add.
    pub can_add: bool,
    pub hotkey: &'static str,
    pub loop_seconds: u32,
    /// Nothing while the link is turned off.
    pub link: Option<LinkState>,
}

/// What the user does in the dock.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    QuickAdd,
    Create {
        name: String,
        frame: bool,
    },
    /// Closes the panel and keeps what is saved.
    Close,
    /// Closes the panel and removes the new character again.
    Discard,
    Snapshot,
    /// Starts a recording, ends it, or ends the search for a smooth loop.
    Record,
    CancelCapture,
    SkipPortrait,
    ResetFrame,
    Undo,
    ViewInGallery,
    Retry,
    ChooseCollection(String),
    SetPosition(DockPosition),
    SetLoopSeconds(u32),
    Disable,
    Import,
    Apply,
    UndoApply,
    CloseLinkError,
    RetryLink,
}

struct Editing {
    game: Game,
    /// When the dock lost the keyboard, until it is known what is in front instead.
    left_at: Option<f64>,
}

#[derive(Default)]
pub struct Dock {
    prefs: DockPreferences,
    /// False while another program holds the file with the dock's settings. The dock stays away
    /// until then, because the user may have turned it off or chosen another collection.
    prefs_loaded: bool,
    /// The windows over the game. There are none in tests.
    surface: Option<Surface>,
    monitor: Option<Monitor>,
    guard: Option<CursorGuard>,
    /// What the guard was told last, and where the dock is in its window.
    guarded: Option<Guard>,
    outline: Vec<[f32; 4]>,
    link: Option<LiveLink>,
    /// The game while it is in front.
    game: Option<Game>,
    /// The game behind the dock while a text field of the dock has the keyboard.
    editing: Option<Editing>,
    panel: Panel,
    /// A new character is being saved or taken back.
    saving: bool,
    draft: Option<Draft>,
    drafts: u64,
    /// Quick add while it waits for the clipboard: its number, and when it stops waiting.
    adding: Option<(u64, f64)>,
    clipboard: Clipboard,
    target: Option<Target>,
    detecting: bool,
    /// Whether the game just came back to the front.
    resumed: bool,
    last_detection: f64,
    next_look: f64,
    applied: Option<Applied>,
    applies: u64,
    /// What the link does at the moment.
    link_work: Option<LinkWork>,
    /// When Apply stops waiting for the clipboard, which it reads first.
    clipboard_until: Option<f64>,
    /// What "Try again" repeats after an error of the link.
    last_link_action: Option<LinkAction>,
    /// Rises when the link is turned off, so that late answers are ignored.
    link_session: u64,
    shown: DockState,
}

impl Dock {
    pub fn new(surface: Option<Surface>, link: Option<LiveLink>) -> Dock {
        Dock {
            surface,
            link,
            ..Default::default()
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.prefs.enabled
    }

    pub fn link_enabled(&self) -> bool {
        self.prefs.live_link == LinkChoice::On
    }

    /// The game the dock belongs to, also while one of its text fields has the keyboard.
    fn game(&self) -> Option<&Game> {
        let editing = self.editing.as_ref().map(|editing| &editing.game);
        self.game.as_ref().or(editing)
    }

    /// False while another program holds the file with the user's settings.
    pub fn has_settings(&self) -> bool {
        self.prefs_loaded
    }

    /// Whether something runs that the next command has to wait for.
    fn is_busy(&self) -> bool {
        self.saving || self.adding.is_some() || self.link_work.is_some()
    }

    /// Ends everything that works for the dock. Dropping the link waits for a change of DNA that
    /// has begun.
    pub fn shut_down(&mut self) -> Option<LiveLink> {
        self.guard = None;
        self.monitor = None;
        self.surface = None;
        self.link.take().inspect(|link| link.set_enabled(false))
    }
}

impl Gallery {
    /// Reads the dock's settings, and starts the dock with them.
    pub fn load_dock_settings(&mut self) -> Result<(), String> {
        self.dock.prefs = DockPreferences::load(&self.data_dir)?;
        self.dock.prefs_loaded = true;
        if let Some(link) = &self.dock.link {
            link.set_enabled(self.dock.link_enabled());
        }
        if self.dock.prefs.enabled {
            self.follow_game();
        }
        self.publish_dock();
        Ok(())
    }

    /// Asks once whether the link may be used, as soon as nothing else is open. True if it does.
    fn ask_about_link(&mut self) -> bool {
        let undecided =
            self.dock.prefs_loaded && self.dock.prefs.live_link == LinkChoice::Undecided;
        let asks = undecided && self.dialog.is_none() && self.popup.is_none();
        if asks {
            self.dialog = Some(Dialog::LiveLinkConsent);
        }
        asks
    }

    /// Changes the dock's settings, but never before the user's own were read.
    fn change_dock_prefs(
        &mut self,
        change: impl FnOnce(&mut DockPreferences),
    ) -> Result<(), String> {
        if !self.dock.prefs_loaded {
            self.load_dock_settings()?;
        }
        let mut changed = self.dock.prefs.clone();
        change(&mut changed);
        changed.save(&self.data_dir)?;
        self.dock.prefs = changed;
        Ok(())
    }

    pub fn toggle_dock(&mut self, tx: &mut Tx) {
        let enabled = !self.dock.prefs.enabled;
        if let Err(error) = self.change_dock_prefs(|prefs| prefs.enabled = enabled) {
            return self.inform(error, tx);
        }
        if !enabled {
            self.stop_following_game(tx);
            return self.done("CK3 game dock disabled.", tx);
        }
        if self.follow_game() {
            self.done("CK3 game dock enabled. Focus CK3 to use it.", tx);
        } else {
            let error =
                "The CK3 dock could not start. Use a supported Windows session and try again.";
            self.inform(error, tx);
        }
    }

    /// Notices from now on when the game comes to the front.
    fn follow_game(&mut self) -> bool {
        if self.dock.surface.is_none() || self.dock.monitor.is_some() {
            return true;
        }
        let app = self.app.clone();
        let monitor = Monitor::start(move |game| {
            app.update(move |s, tx| s.game_changed(game, tx));
        });
        if let Err(error) = &monitor {
            eprintln!("The game dock could not start: {error}");
        }
        self.dock.monitor = monitor.ok();
        self.dock.monitor.is_some()
    }

    fn stop_following_game(&mut self, tx: &mut Tx) {
        self.dock.monitor = None;
        self.close_draft(tx);
        self.dock.applied = None;
        self.game_changed(None, tx);
    }

    pub fn game_changed(&mut self, game: Option<Game>, tx: &mut Tx) {
        let before = self.dock.game.take();
        self.dock.game = game;
        if self.dock.game.is_some() {
            self.dock.editing = None;
        }
        let window = |game: &Option<Game>| game.as_ref().map(|game| game.hwnd);
        let lost = before.is_some() && window(&before) != window(&self.dock.game);
        if lost && self.dock.editing.is_none() {
            self.game_lost(tx);
        }
        if let Some(size) = self.dock.game.as_ref().map(|game| game.client) {
            let picture = capture::geometry::Size {
                width: size.width.max(0) as u32,
                height: size.height.max(0) as u32,
            };
            self.refit_live(picture, tx);
        }
        self.publish_dock();
    }

    /// Another program came to the front, or the game was closed.
    fn game_lost(&mut self, tx: &mut Tx) {
        self.dock.resumed = true;
        self.dock.target = None;
        self.dock.clipboard = Clipboard::default();
        self.dock.adding = None;
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.place == Place::Dock)
        {
            self.cancel_live(None, tx);
            let error =
                "CK3 is no longer in the foreground. The character and DNA are still saved.";
            self.dock_error(error);
        }
    }

    /// A text field of the dock takes the keyboard from the game, or gives it back.
    pub fn dock_editing(&mut self, editing: bool) {
        if editing {
            let game = self.dock.game().cloned();
            self.dock.editing = game.map(|game| Editing {
                game,
                left_at: None,
            });
        } else if let Some(Editing { game, .. }) = self.dock.editing.take() {
            window::let_go_of_keyboard();
            let restored = self
                .dock
                .monitor
                .as_ref()
                .is_some_and(|monitor| monitor.restore_focus(game.hwnd));
            /* The confirmation from Windows comes later. Until then the game it was given
            back to is the right one for the next command. */
            if self.dock.game.is_none() && restored {
                self.dock.game = Some(game);
            }
        }
        self.publish_dock();
    }

    /// The dock lost the keyboard without giving it back: the user clicked into the game, or went
    /// to another program.
    pub fn dock_left(&mut self, tx: &mut Tx) {
        if self.dock.game.is_some() {
            self.dock.editing = None;
        } else if let Some(editing) = &mut self.dock.editing {
            editing.left_at = Some(tx.clock());
            self.settle_leaving(tx.clock(), tx);
        }
    }

    /// Finds out which of the two it was. In the game, the monitor reports it any moment.
    fn settle_leaving(&mut self, now: f64, tx: &mut Tx) {
        let Some(Editing {
            game,
            left_at: Some(left_at),
        }) = &self.dock.editing
        else {
            return;
        };
        let front = self.dock.monitor.as_ref().and_then(Monitor::front);
        if !is_left(front, game.hwnd, now - left_at) {
            return tx.wake_after(FRONT_INTERVAL);
        }
        self.dock.editing = None;
        self.game_lost(tx);
        self.publish_dock();
    }

    pub fn dock_command(&mut self, command: Command, tx: &mut Tx) {
        let game = self.dock.game().cloned();
        let needs_game = !matches!(
            command,
            /* Saving works without the game. Only a portrait needs it afterwards. */
            Command::Create { .. }
                | Command::Close
                | Command::Discard
                | Command::ViewInGallery
                | Command::Disable
                | Command::SetPosition(_)
                | Command::ChooseCollection(_)
                | Command::SetLoopSeconds(_)
                | Command::CloseLinkError
                | Command::CancelCapture
        );
        if needs_game && game.is_none() {
            return self.dock_error("CK3 is no longer in the foreground.");
        }
        /* The buttons that wait for something are off meanwhile. This is for clicks that were
        on their way already. */
        let waits = matches!(
            command,
            Command::QuickAdd
                | Command::Create { .. }
                | Command::Snapshot
                | Command::Undo
                | Command::Retry
                | Command::Import
                | Command::Apply
                | Command::UndoApply
                | Command::RetryLink
        );
        if waits && self.dock.is_busy() {
            return;
        }
        match command {
            Command::QuickAdd => self.quick_add(tx),
            Command::Create { name, frame } => self.create_from_dock(name, frame, tx),
            Command::Close => self.close_draft(tx),
            Command::Discard => self.discard_draft(tx),
            Command::Snapshot => self.take_snapshot(),
            Command::Record => self.press_capture_hotkey(tx),
            Command::CancelCapture => self.cancel_dock_capture(tx),
            Command::SkipPortrait => {
                self.cancel_live(None, tx);
                self.dock_success("Character and DNA saved.");
            }
            Command::ResetFrame => self.reset_live_crop(tx),
            Command::Undo => self.undo_draft(tx),
            Command::ViewInGallery => self.view_draft(tx),
            Command::Retry => self.retry_draft(tx),
            Command::ChooseCollection(name) => {
                if let Err(error) = self.change_dock_prefs(|prefs| prefs.collection = name) {
                    self.inform(error, tx);
                }
            }
            Command::SetPosition(position) => {
                let change = |prefs: &mut DockPreferences| prefs.position = position;
                if let Err(error) = self.change_dock_prefs(change) {
                    self.inform(error, tx);
                }
            }
            Command::SetLoopSeconds(seconds) => self.set_loop_seconds(seconds, tx),
            Command::Disable => self.toggle_dock(tx),
            Command::Import => self.link_import(),
            Command::Apply => self.link_apply(tx),
            Command::UndoApply => self.link_undo(),
            Command::CloseLinkError => self.close_link_error(),
            Command::RetryLink => self.retry_link(tx),
        }
        self.publish_dock();
    }

    fn dock_error(&mut self, message: impl Into<String>) {
        self.dock.saving = false;
        self.dock.panel = Panel::Error {
            message: message.into(),
            live: false,
            again: true,
        };
        self.publish_dock();
    }

    /// The user's own collections, also while the gallery shows a sample.
    fn own_collections(&self) -> &[archive::Collection] {
        self.own.as_ref().unwrap_or(&self.collections)
    }

    /// The collection new characters go to.
    fn destination(&self) -> String {
        let collections = self.own_collections();
        let known = |name: &str| {
            collections
                .iter()
                .any(|c| c.name == name)
                .then(|| name.to_owned())
        };
        known(&self.dock.prefs.collection)
            .or_else(|| known(&self.open))
            .or_else(|| collections.first().map(|c| c.name.clone()))
            .unwrap_or_default()
    }

    /// Without this, a renamed destination would look deleted, and later characters would go
    /// to another collection.
    pub fn dock_collection_renamed(&mut self, old: &str, new: &str) {
        if self.dock.prefs.collection == old {
            /* Not worth a message: the user did not change a setting. */
            let _ = self.change_dock_prefs(|prefs| prefs.collection = new.to_owned());
            self.dock.prefs.collection = new.to_owned();
        }
        if let Some(draft) = self
            .dock
            .draft
            .as_mut()
            .filter(|draft| draft.collection == old)
        {
            draft.collection = new.to_owned();
        }
    }

    /// Something changed that the dock shows as well.
    pub fn sync_dock(&mut self) {
        self.dock_changed = true;
    }

    /// Runs before every frame of the gallery. True when something in its window changed.
    pub fn poll_dock(&mut self, now: f64, tx: &mut Tx) -> bool {
        let compact = self.dock.game.is_some() && self.dock_panel() == Panel::Compact;
        if compact && self.dock.prefs.enabled && self.dock.surface.is_some() {
            if now >= self.dock.next_look {
                self.dock.next_look = now + LOOK_INTERVAL_MS as f64 / 1000.0;
                self.look_at_clipboard(now, tx);
                self.look_for_target(now);
            }
            tx.wake_after(Duration::from_millis(LOOK_INTERVAL_MS));
        }
        self.settle_leaving(now, tx);
        self.watch_quick_add(now, tx);
        self.watch_link(now, tx);
        if std::mem::take(&mut self.dock_changed) {
            self.publish_dock();
        }
        self.ask_about_link()
    }

    fn dock_panel(&self) -> Panel {
        let live = self.live.as_ref().filter(|live| live.place == Place::Dock);
        match live.map(|live| live.phase) {
            Some(Phase::Opening | Phase::Ready) => {
                let name = self.draft_name();
                Panel::Framing { name }
            }
            Some(phase) => Panel::Capturing { phase },
            None => self.dock.panel.clone(),
        }
    }

    /// The collection the dock names: where the character went that was just saved, or else where
    /// the next one goes.
    fn shown_destination(&self) -> String {
        match (&self.dock.panel, &self.dock.draft) {
            (Panel::Success { .. }, Some(draft)) => draft.collection.clone(),
            _ => self.destination(),
        }
    }

    /// Sends the windows over the game what they have to show now.
    pub fn publish_dock(&mut self) {
        let collections: Vec<String> = self
            .own_collections()
            .iter()
            .map(|c| c.name.clone())
            .collect();
        let link = self.dock.link_enabled().then(|| LinkState {
            target: self.dock.target.as_ref().map(|target| target.name.clone()),
            source: self.link_source_name(),
            applied: self.dock.applied.clone(),
        });
        let state = DockState {
            panel: self.dock_panel(),
            busy: self.dock.is_busy(),
            collections: collections.into(),
            collection: self.shown_destination(),
            position: self.dock.prefs.position,
            can_add: self.dock.clipboard.dna.is_some(),
            hotkey: HOTKEYS[0],
            loop_seconds: self.settings.loop_search_seconds,
            link,
        };
        let live = self.live.as_ref().filter(|live| live.place == Place::Dock);
        let crop = live.map(|live| (live.crop, live.phase == Phase::Ready));
        let enabled = self.dock.prefs.enabled;
        let game = self.dock.game().filter(|_| enabled).cloned();
        if let Some(surface) = &mut self.dock.surface {
            surface.show(&state, game.as_ref(), crop);
        }
        self.dock.shown = state;
        self.update_guard();
    }

    /// A display came, went or changed. The windows over the game have to follow, even if the
    /// game itself stays where it is.
    pub fn displays_changed(&mut self) {
        if let Some(surface) = &mut self.dock.surface {
            surface.place_again();
        }
        self.publish_dock();
        self.hud.place();
    }

    /// The dock says where it is in its window now.
    pub fn dock_outline(&mut self, outline: Vec<[f32; 4]>) {
        self.dock.outline = outline;
        self.update_guard();
    }

    /// At the top edge of the screen the game would scroll its map while the pointer is on the
    /// dock.
    fn update_guard(&mut self) {
        let game = self.dock.game().filter(|_| self.dock.prefs.enabled);
        let surface = self.dock.surface.as_ref();
        let guard = game.zip(surface).map(|(game, surface)| Guard {
            game: game.client,
            regions: self
                .dock
                .outline
                .iter()
                .filter_map(|part| surface.on_screen(*part))
                .collect(),
            engages: self.dock.game.is_some(),
        });
        if guard != self.dock.guarded {
            self.dock.guarded = guard.clone();
            self.dock
                .guard
                .get_or_insert_with(CursorGuard::new)
                .set(guard);
        }
    }
}
