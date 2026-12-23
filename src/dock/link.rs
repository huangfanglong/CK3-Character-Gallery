//! Live Game Link: reading the DNA of the character that is open in the game, and writing DNA
//! to it when the user says so.

use std::time::Duration;

use archive::{DockPreferences, LiveLink as LinkChoice, now};
use live_link::Game;
use rune::Tx;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;

use super::{Applied, Panel};
use crate::gallery::{Dialog, Gallery};

/// Seconds between two looks for the open character.
const DETECT_INTERVAL: f64 = 1.0;

/// Seconds after which the dock no longer waits for the game. The first look for the open
/// character can search all of its memory.
const LIMIT: f64 = 90.0;
const DETECT_LIMIT: f64 = 600.0;

/// The DNA in the clipboard, known only while the dock is visible.
#[derive(Default)]
pub struct Clipboard {
    /// The number Windows gave the contents that were read last.
    sequence: Option<u32>,
    pub dna: Option<String>,
    /// "Persistent" or "Base64" if the link can write it to the game.
    kind: Option<&'static str>,
}

impl Clipboard {
    fn read(&mut self, text: &str) {
        let dna = text.trim();
        self.dna = archive::is_valid_dna(dna).then(|| dna.to_owned());
        let kind = |dna: &str| {
            if live_link::dna::parse_persistent(dna).is_ok() {
                Some("Persistent")
            } else {
                live_link::dna::decode_base64(dna)
                    .is_ok()
                    .then_some("Base64")
            }
        };
        self.kind = self.dna.as_deref().and_then(kind);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    Import,
    Apply,
    Undo,
}

/// An action that is not finished yet. There is only one at a time.
pub struct LinkWork {
    action: LinkAction,
    /// The link was turned off since. It forgets what could be undone, but a change that has
    /// begun is still finished.
    turned_off: bool,
}

impl Gallery {
    pub fn answer_live_link(&mut self, enabled: bool, tx: &mut Tx) {
        let choice = if enabled {
            LinkChoice::On
        } else {
            LinkChoice::Declined
        };
        if let Err(error) = self.change_dock_prefs(tx, |prefs| prefs.live_link = choice) {
            return self.inform(error, tx);
        }
        if matches!(self.dialog, Some(Dialog::LiveLinkConsent)) {
            self.dialog = None;
        }
        self.apply_link_setting();
        self.done(
            if enabled {
                "Live Game Link enabled. Focus CK3 and hover the dock to import or apply DNA."
            } else {
                "Live Game Link will stay off. You can enable it later in File."
            },
            tx,
        );
    }

    pub fn toggle_live_link(&mut self, tx: &mut Tx) {
        if !self.dock.link_enabled() {
            return self.answer_live_link(true, tx);
        }
        let turn_off = |prefs: &mut DockPreferences| prefs.live_link = LinkChoice::Off;
        if let Err(error) = self.change_dock_prefs(tx, turn_off) {
            return self.inform(error, tx);
        }
        self.apply_link_setting();
        self.done(
            "Live Game Link disabled. Pending live previews were cancelled.",
            tx,
        );
    }

    fn apply_link_setting(&mut self) {
        let enabled = self.dock.link_enabled();
        if let Some(link) = &self.dock.link {
            link.set_enabled(enabled);
        }
        if !enabled {
            self.dock.target = None;
            self.dock.applied = None;
            match &mut self.dock.link_work {
                /* The user has to hear how a change of DNA ended. */
                Some(work) if work.action != LinkAction::Import => work.turned_off = true,
                _ => {
                    self.forget_link_work();
                    self.dock.last_link_action = None;
                    /* Only a panel of the link closes with it. A draft or a portrait is the
                    user's own work. */
                    if matches!(self.dock.panel, Panel::Error { live: true, .. }) {
                        self.dock.panel = Panel::Compact;
                    }
                }
            }
        }
        self.publish_dock();
    }

    /// Answers that are still on their way come too late from now on.
    fn forget_link_work(&mut self) {
        self.dock.link_session += 1;
        self.dock.link_work = None;
        self.dock.detecting = false;
        self.dock.link_deadline = None;
    }

    /// Takes the action that an answer belongs to. Nothing if the answer comes too late.
    fn finish_link_work(&mut self, session: u64) -> Option<LinkWork> {
        if self.dock.link_session != session {
            return None;
        }
        self.dock.link_deadline = None;
        self.dock.link_work.take()
    }

    /// Without this, a game that does not answer would block the dock until the next start.
    pub(super) fn give_up_on_link_if_late(&mut self, now: f64) {
        if self
            .dock
            .link_deadline
            .is_none_or(|deadline| now < deadline)
        {
            return;
        }
        let action = self.dock.link_work.as_ref().map(|work| work.action);
        self.forget_link_work();
        self.dock.applied = None;
        if let Some(link) = &mut self.dock.link {
            link.restart();
        }
        match action {
            Some(LinkAction::Import) => self.link_error(
                "CK3 did not respond in time. The live-game operation was interrupted.".into(),
            ),
            Some(_) => self.link_error(
                "CK3 stopped responding during a write. Check the character in CK3 before saving; the final DNA state is unconfirmed.".into(),
            ),
            None => {}
        }
    }

    /// What Apply would write, in the words the user sees. Copied DNA comes first.
    pub(super) fn link_source_name(&self) -> Option<String> {
        if let Some(kind) = self.dock.clipboard.kind {
            return Some(format!("{kind} clipboard DNA"));
        }
        self.linked_selection().map(|c| c.name.clone())
    }

    /// The selected character, if its DNA can be written to the game.
    fn linked_selection(&self) -> Option<&archive::Character> {
        let character = self.selected_character().filter(|_| !self.is_sample())?;
        live_link::dna::is_applicable_record(&character.dna).then_some(character)
    }

    fn linked_game(&self) -> Option<Game> {
        let game = self.dock.game()?;
        Some(Game {
            pid: game.pid,
            executable: game.executable.clone(),
        })
    }

    pub(super) fn look_at_clipboard(&mut self, tx: &mut Tx) {
        // SAFETY: only asks for a number.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if self.dock.clipboard.sequence == Some(sequence) {
            return;
        }
        self.dock.clipboard.sequence = Some(sequence);
        tx.read_clipboard(move |s: &mut Gallery, content, _| {
            if s.dock.clipboard.sequence != Some(sequence) {
                return;
            }
            s.dock.clipboard.read(content.text());
            s.publish_dock();
        });
    }

    pub(super) fn look_for_target(&mut self, now: f64) {
        let due = now >= self.dock.last_detection + DETECT_INTERVAL;
        if !self.dock.link_enabled() || self.dock.detecting || self.dock.is_busy() || !due {
            return;
        }
        let (Some(link), Some(game)) = (&self.dock.link, self.linked_game()) else {
            return;
        };
        self.dock.last_detection = now;
        self.dock.detecting = true;
        self.dock.link_deadline = Some(now + DETECT_LIMIT);
        let (app, session, pid) = (self.app.clone(), self.dock.link_session, game.pid);
        /* The buttons stay off until a character is found, so coming back to the game is the
        user's way to have a failed search tried again at once. */
        let resumed = std::mem::take(&mut self.dock.resumed);
        link.detect(game, resumed, move |found| {
            app.update(move |s, _| {
                if s.dock.link_session != session {
                    return;
                }
                s.dock.detecting = false;
                if s.dock.link_work.is_none() {
                    s.dock.link_deadline = None;
                }
                let same_game = s.dock.game.as_ref().is_some_and(|game| game.pid == pid);
                /* No open window and a game that is still loading are ordinary. */
                s.dock.target = found.ok().filter(|_| same_game);
                s.publish_dock();
            });
        });
    }

    /// Prepares an action of the link. Nothing if it cannot start.
    fn begin_link(&mut self, action: LinkAction, tx: &mut Tx) -> Option<Game> {
        if self.dock.link_work.is_some() {
            return None;
        }
        self.dock.last_link_action = Some(action);
        if !self.dock.link_enabled() {
            self.link_error(
                "Live Game Link is turned off. Enable it in File → Live Game Link.".into(),
            );
            return None;
        }
        let game = self.linked_game();
        if game.is_none() {
            self.link_error("Focus CK3 before using Live Game Link.".into());
            return None;
        }
        self.dock.link_work = Some(LinkWork {
            action,
            turned_off: false,
        });
        self.dock.link_deadline = Some(tx.clock() + LIMIT);
        tx.wake_after(Duration::from_secs_f64(LIMIT + 0.1));
        game
    }

    fn link_error(&mut self, message: String) {
        self.dock.panel = Panel::Error {
            message,
            live: true,
        };
        self.publish_dock();
    }

    pub(super) fn retry_link(&mut self, tx: &mut Tx) {
        self.dock.panel = Panel::Compact;
        match self.dock.last_link_action {
            Some(LinkAction::Import) => self.link_import(tx),
            Some(LinkAction::Apply) => self.link_apply(tx),
            Some(LinkAction::Undo) => self.link_undo(tx),
            None => {}
        }
    }

    pub(super) fn close_link_error(&mut self) {
        self.dock.last_link_action = None;
        self.dock.panel = Panel::Compact;
    }

    pub(super) fn link_import(&mut self, tx: &mut Tx) {
        let Some(game) = self.begin_link(LinkAction::Import, tx) else {
            return;
        };
        self.dock.applied = None;
        let (app, session) = (self.app.clone(), self.dock.link_session);
        let Some(link) = &self.dock.link else { return };
        link.import(game, move |imported| {
            app.update(move |s, tx| {
                if s.finish_link_work(session).is_none() {
                    return;
                }
                match imported {
                    Ok(imported) => {
                        s.dock.last_link_action = None;
                        let genes = imported.gene_count;
                        tx.announce(
                            format!("{genes} genes imported as persistent DNA. Hairstyle, beard, and clothing are not in this DNA array."),
                            rune::LiveRegion::Polite,
                        );
                        s.open_draft(imported.dna, imported.target.name, true);
                        s.publish_dock();
                    }
                    Err(error) => s.link_error(error),
                }
            });
        });
    }

    pub(super) fn link_apply(&mut self, tx: &mut Tx) {
        /* From here on a second click does nothing. It would take the DNA that the first one
        wrote for the original, and Undo could not bring the real one back. */
        let Some(game) = self.begin_link(LinkAction::Apply, tx) else {
            return;
        };
        let session = self.dock.link_session;
        /* The clipboard can have changed since the button was turned on. */
        tx.read_clipboard(move |s: &mut Gallery, content, _| {
            if s.dock.link_session != session {
                return;
            }
            s.dock.clipboard.read(content.text());
            let copied = s.dock.clipboard.dna.clone().filter(|_| s.dock.clipboard.kind.is_some());
            let dna = copied.or_else(|| s.linked_selection().map(|c| c.dna.clone()));
            let turned_off = s.dock.link_work.as_ref().is_some_and(|work| work.turned_off);
            let problem = match dna {
                _ if turned_off => "Live Game Link was turned off.",
                Some(dna) => return s.apply_dna(game, dna),
                None => "Copy persistent or Base64 DNA, or select a gallery character with persistent Ruler Designer DNA in Bloodline first.",
            };
            s.finish_link_work(session);
            s.link_error(problem.into());
        });
    }

    fn apply_dna(&mut self, game: Game, dna: String) {
        self.dock.applied = None;
        let (app, session) = (self.app.clone(), self.dock.link_session);
        let Some(link) = &self.dock.link else { return };
        link.apply(game, dna, move |applied| {
            app.update(move |s, _| s.dna_applied(session, applied));
        });
    }

    pub(super) fn dna_applied(
        &mut self,
        session: u64,
        applied: Result<live_link::Applied, String>,
    ) {
        let Some(work) = self.finish_link_work(session) else {
            return;
        };
        let applied = match applied {
            Ok(applied) => applied,
            Err(error) => return self.link_error(error),
        };
        self.dock.last_link_action = None;
        let name = applied.target.name;
        if work.turned_off {
            return self.dock_error(format!(
                "Live Game Link was turned off while it changed {name}. The new DNA is in CK3 and can no longer be undone here. Check the character before you save."
            ));
        }
        self.dock.applies += 1;
        self.dock.applied = Some(Applied {
            id: self.dock.applies,
            name,
            undo_until: applied.undo_until,
        });
        self.publish_dock();
    }

    pub(super) fn link_undo(&mut self, tx: &mut Tx) {
        if self
            .dock
            .applied
            .as_ref()
            .is_none_or(|applied| applied.undo_until <= now())
        {
            self.dock.last_link_action = Some(LinkAction::Undo);
            return self.link_error("The guarded undo window has expired.".into());
        }
        let Some(game) = self.begin_link(LinkAction::Undo, tx) else {
            return;
        };
        let (app, session) = (self.app.clone(), self.dock.link_session);
        let Some(link) = &self.dock.link else { return };
        link.undo(game, move |undone| {
            app.update(move |s, _| s.dna_restored(session, undone));
        });
    }

    pub(super) fn dna_restored(
        &mut self,
        session: u64,
        restored: Result<live_link::Target, String>,
    ) {
        let Some(work) = self.finish_link_work(session) else {
            return;
        };
        let target = match restored {
            Ok(target) => target,
            Err(error) => return self.link_error(error),
        };
        self.dock.last_link_action = None;
        self.dock.applied = None;
        if work.turned_off {
            let name = target.name;
            return self.dock_error(format!(
                "Live Game Link was turned off while it restored {name}. The previous DNA is back in CK3. Check the character before you save."
            ));
        }
        self.publish_dock();
    }
}
