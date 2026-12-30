//! A new character on its way from the game into the archive: from the copied DNA to the
//! portrait, and back again if the user changes their mind.

use archive::now;
use rune::Tx;

use super::Panel;
use super::link::{CLIPBOARD_LIMIT, WATCH_INTERVAL};
use crate::gallery::Gallery;
use crate::live::{Phase, Place};

/// How long a new character can be taken back, in milliseconds.
const UNDO_MS: i64 = 12_000;

const BUSY: &str = "Finish or cancel the open gallery editor or capture before using the CK3 dock.";

pub struct Draft {
    id: u64,
    dna: String,
    name: String,
    pub collection: String,
    /// Once it is in the archive: its ID and when it was changed last.
    saved: Option<(String, Option<i64>)>,
    /// Whether the user wants a portrait as well. "Try again" repeats that.
    frame: bool,
    /// Closed while it was being saved. It is removed as soon as that is done.
    discarded: bool,
}

impl Gallery {
    pub(super) fn draft_name(&self) -> String {
        let draft = self.dock.draft.as_ref();
        let saved = draft.and_then(|draft| draft.saved.as_ref());
        let character = saved.and_then(|(id, _)| self.character(id));
        character
            .map(|c| c.name.clone())
            .or(draft.map(|d| d.name.clone()))
            .unwrap_or_default()
    }

    /// Opens a draft. Nothing is saved before the user decides so.
    pub(super) fn open_draft(&mut self, dna: String, name: String, imported: bool) {
        self.dock.drafts += 1;
        let id = self.dock.drafts;
        self.dock.panel = Panel::Draft {
            id,
            name: name.clone(),
            imported,
        };
        self.dock.draft = Some(Draft {
            id,
            dna,
            name,
            collection: String::new(),
            saved: None,
            frame: false,
            discarded: false,
        });
    }

    pub(super) fn quick_add(&mut self, tx: &mut Tx) {
        self.dock.drafts += 1;
        let number = self.dock.drafts;
        self.dock.adding = Some((number, tx.clock() + CLIPBOARD_LIMIT));
        /* The clipboard can have changed since the button was turned on. */
        tx.read_clipboard(move |s: &mut Gallery, content, _| {
            let is_expected = |adding: &mut (u64, f64)| adding.0 == number;
            if s.dock.adding.take_if(is_expected).is_none() {
                /* Too late. The user went on with something else. */
                return;
            }
            let dna = content.text().trim().to_owned();
            if archive::is_valid_dna(&dna) {
                s.open_draft(dna, String::new(), false);
                s.publish_dock();
            } else {
                s.dock.clipboard = Default::default();
                let error = "Copy persistent or Base64 DNA in CK3 before using Quick add.";
                s.dock_error(error);
            }
        });
    }

    /// The program that owns the clipboard can hang.
    pub(super) fn watch_quick_add(&mut self, now: f64, tx: &mut Tx) {
        let Some((_, until)) = self.dock.adding else {
            return;
        };
        if now < until {
            return tx.wake_after(WATCH_INTERVAL);
        }
        self.dock.adding = None;
        self.dock_error("The clipboard did not answer in time. Nothing was added.");
    }

    pub(super) fn create_from_dock(&mut self, name: String, frame: bool, tx: &mut Tx) {
        let collection = self.destination();
        if let Some(draft) = &mut self.dock.draft {
            draft.name = name;
            draft.collection = collection;
            draft.frame = frame;
        }
        self.save_draft(tx);
    }

    /// Repeats what went wrong. A character that is saved already is not saved again.
    pub(super) fn retry_draft(&mut self, tx: &mut Tx) {
        if self.dock.draft.is_none() {
            self.dock.panel = Panel::Compact;
            return;
        }
        self.save_draft(tx);
    }

    fn save_draft(&mut self, tx: &mut Tx) {
        if self.dialog.is_some() || self.live.is_some() {
            return self.dock_error(BUSY);
        }
        let known = |s: &Gallery, name: &str| s.own_collections().iter().any(|c| c.name == name);
        let Some(draft) = &self.dock.draft else {
            return;
        };
        if draft.saved.is_some() {
            return self.after_saving();
        }
        if !known(self, &draft.collection) {
            let error = "That destination collection no longer exists. Choose another gallery.";
            return self.dock_error(error);
        }
        let (id, name, dna) = (draft.id, draft.name.clone(), draft.dna.clone());
        let collection = draft.collection.clone();
        self.dock.saving = true;
        self.add_character(
            &name,
            &dna,
            &collection,
            false,
            tx,
            move |s, character, tx| {
                let modified = character
                    .as_ref()
                    .and_then(|c| s.character(c))
                    .and_then(|c| c.modified);
                /* If it was closed, the dock may already work on the next one. */
                let Some(draft) = s.dock.draft.as_mut().filter(|draft| draft.id == id) else {
                    return;
                };
                s.dock.saving = false;
                let Some(character) = character else {
                    let error = "The new character could not be saved. No record was added.";
                    return s.dock_error(error);
                };
                draft.saved = Some((character, modified));
                if draft.discarded {
                    s.discard_draft(tx);
                } else {
                    s.after_saving();
                }
                s.publish_dock();
            },
        );
    }

    fn after_saving(&mut self) {
        let Some(draft) = &self.dock.draft else {
            return;
        };
        let Some((character, _)) = draft.saved.clone() else {
            return;
        };
        if !draft.frame {
            return self.dock_success("DNA saved. You can add a portrait later.");
        }
        let still_saved = |error: String| format!("{error} The character and DNA are still saved.");
        let Some(game) = self.dock.game().cloned() else {
            let error = "CK3 is no longer in the foreground.".to_owned();
            return self.dock_error(still_saved(error));
        };
        let picture = capture::geometry::Size {
            width: game.client.width.max(0) as u32,
            height: game.client.height.max(0) as u32,
        };
        let started = self.start_live(Place::Dock, &character, game.hwnd, Some(picture), 0);
        self.dock.panel = Panel::Compact;
        if let Err(error) = started {
            self.dock_error(still_saved(error));
        }
    }

    pub(super) fn dock_success(&mut self, message: &str) {
        self.dock.saving = false;
        self.dock.panel = Panel::Success {
            message: message.into(),
            undo_until: now() + UNDO_MS,
        };
    }

    /// A new portrait changes the character. That must not count as a change by the user, or it
    /// could not be taken back any more.
    pub fn note_draft_portrait(&mut self) {
        let character = match &self.dock.draft {
            Some(Draft {
                saved: Some((id, _)),
                ..
            }) => self.character(id),
            _ => None,
        };
        let modified = character.and_then(|c| c.modified);
        if let Some(Draft {
            saved: Some((_, last_change)),
            ..
        }) = &mut self.dock.draft
        {
            *last_change = modified;
        }
    }

    pub fn dock_portrait_saved(&mut self) {
        self.dock_success("Portrait and DNA saved.");
        self.publish_dock();
    }

    pub fn dock_capture_failed(&mut self, error: String) {
        self.dock_error(error);
    }

    pub fn cancel_dock_capture(&mut self, tx: &mut Tx) {
        let running = self
            .live
            .as_ref()
            .is_some_and(|live| live.phase != Phase::Ready);
        self.cancel_live(None, tx);
        if running {
            self.dock_success("Capture cancelled. The character and DNA are still saved.");
        }
    }

    /// Closes the panel. What is saved stays.
    pub(super) fn close_draft(&mut self, tx: &mut Tx) {
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.place == Place::Dock)
        {
            self.cancel_live(None, tx);
        }
        self.dock.panel = Panel::Compact;
        self.dock.draft = None;
        self.dock.saving = false;
        self.dock.adding = None;
    }

    /// Closes the panel and removes the character, if it was saved already.
    pub(super) fn discard_draft(&mut self, tx: &mut Tx) {
        if let Some(draft) = self
            .dock
            .draft
            .as_mut()
            .filter(|d| d.saved.is_none() && self.dock.saving)
        {
            draft.discarded = true;
            self.dock.panel = Panel::Compact;
            return;
        }
        let draft = self.dock.draft.take();
        self.close_draft(tx);
        if let Some((character, modified)) = draft.and_then(|draft| draft.saved) {
            self.remove_new_character(&character, modified, tx, |s, result, tx| {
                if let Err(error) = result {
                    s.inform(error, tx);
                }
            });
        }
    }

    pub(super) fn undo_draft(&mut self, tx: &mut Tx) {
        let Panel::Success { undo_until, .. } = self.dock.panel else {
            return;
        };
        if undo_until <= now() {
            return self.dock_error("The quick-add Undo window has expired.");
        }
        if self.dialog.is_some() {
            return self.dock_error(BUSY);
        }
        let Some(draft) = &self.dock.draft else {
            return;
        };
        let (id, Some((character, modified))) = (draft.id, draft.saved.clone()) else {
            return;
        };
        self.dock.saving = true;
        self.remove_new_character(&character, modified, tx, move |s, result, tx| {
            if s.dock.draft.as_ref().is_none_or(|draft| draft.id != id) {
                return;
            }
            s.dock.saving = false;
            match result {
                Ok(()) => s.close_draft(tx),
                Err(error) => s.dock_error(error),
            }
            s.publish_dock();
        });
    }

    /// Removes a character that was just created, unless it was changed since then.
    fn remove_new_character(
        &mut self,
        id: &str,
        modified: Option<i64>,
        tx: &mut Tx,
        then: impl FnOnce(&mut Gallery, Result<(), String>, &mut Tx) + 'static,
    ) {
        let Some(character) = self.character(id) else {
            let error = "The new character no longer exists. Nothing was undone.";
            return then(self, Err(error.into()), tx);
        };
        if character.modified != modified {
            let error = "This character has changed since it was created. It was not removed.";
            return then(self, Err(error.into()), tx);
        }
        let id = id.to_owned();
        let taken: Vec<_> = self.take_character(&id).into_iter().collect();
        let selected = self.selected.as_ref() == Some(&id);
        if selected {
            self.select(None, tx);
        }
        self.save(tx, move |s, saved, tx| {
            if saved {
                let images = taken.into_iter().flat_map(|taken| taken.character.images);
                s.delete_unused(images.collect(), |_, _, _| {});
                return then(s, Ok(()), tx);
            }
            s.put_back(taken);
            if selected && s.selected.is_none() {
                s.select(Some(id), tx);
            }
            let error = "The archive could not be saved. The character was not removed.";
            then(s, Err(error.into()), tx);
        });
    }

    pub(super) fn view_draft(&mut self, tx: &mut Tx) {
        if self.dialog.is_some() || self.live.is_some() {
            return self.dock_error(BUSY);
        }
        let saved = self
            .dock
            .draft
            .as_ref()
            .and_then(|draft| draft.saved.clone());
        match saved.filter(|(id, _)| self.find(id).is_some()) {
            Some((id, _)) => {
                self.app.show();
                self.app.focus();
                self.all = false;
                self.select(Some(id), tx);
                self.close_draft(tx);
            }
            None => self.dock_error("The character no longer exists."),
        }
    }
}
