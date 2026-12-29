//! Changes to collections and characters. Each one shows at once and is saved. If that fails it
//! is taken back, except for what the user entered about a character, such as names, notes, DNA
//! and colors: that stays, and the next save contains it.

use archive::{Character, Collection, MAX_PORTRAITS, SortMode, note_tags, now};
use rune::{TextEdit, Tx};

use super::{ColorField, Dialog, Focus, Gallery, Place, Rename, Source};

const GONE: &str = "The selected character is no longer available.";

/// The sample and what was open in it, to go back to when the first save fails.
pub struct SampleView {
    sample: Vec<Collection>,
    open: String,
    all: bool,
    sort: SortMode,
    selected: Option<String>,
}

/// A character that was taken out of its collection, and the place it had there.
pub struct Taken {
    collection: String,
    index: usize,
    pub character: Character,
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// A second record with the same portrait files.
fn copied(character: &Character) -> Character {
    let now = Some(now());
    Character {
        id: archive::new_id(),
        created: now,
        modified: now,
        ..character.clone()
    }
}

impl Gallery {
    pub fn take_character(&mut self, id: &str) -> Option<Taken> {
        let Place { collection, index } = self.find(id)?;
        let owner = &mut self.collections[collection];
        Some(Taken {
            collection: owner.name.clone(),
            index,
            character: owner.characters.remove(index),
        })
    }

    /// Returns characters to the places they were taken from, one after the other.
    pub fn put_back(&mut self, taken: Vec<Taken>) {
        for Taken {
            collection,
            index,
            character,
        } in taken.into_iter().rev()
        {
            /* One that was only moved can have been edited since. */
            let character = self
                .take_character(&character.id)
                .map_or(character, |moved| moved.character);
            let owner = self.collections.iter().position(|c| c.name == collection);
            let characters = &mut self.collections[owner.unwrap_or(0)].characters;
            characters.insert(index.min(characters.len()), character);
        }
    }

    pub fn leave_sample(&mut self) -> Option<SampleView> {
        let own = self.own.take()?;
        let view = SampleView {
            sample: std::mem::replace(&mut self.collections, own),
            open: std::mem::take(&mut self.open),
            all: self.all,
            sort: self.sort,
            selected: self.selected.take(),
        };
        self.open = self.collections[0].name.clone();
        self.all = false;
        self.sort = SortMode::Recent;
        Some(view)
    }

    pub fn return_to_sample(&mut self, view: SampleView, tx: &mut Tx) {
        self.own = Some(std::mem::replace(&mut self.collections, view.sample));
        self.open = view.open;
        (self.all, self.sort) = (view.all, view.sort);
        self.select(view.selected, tx);
    }

    pub fn start_empty(&mut self, tx: &mut Tx) {
        self.leave_sample();
        self.clear_filters();
        self.select(None, tx);
    }

    /// Adds a character and saves it. `then` gets its ID, or nothing if it could not be saved.
    pub fn add_character(
        &mut self,
        name: &str,
        dna: &str,
        collection: &str,
        select: bool,
        tx: &mut Tx,
        then: impl FnOnce(&mut Gallery, Option<String>, &mut Tx) + 'static,
    ) {
        if !self.archive_is_open("created", tx) {
            return then(self, None, tx);
        }
        let sample = self.leave_sample();
        let index = self.collections.iter().position(|c| c.name == collection);
        let index = index.unwrap_or_else(|| self.open_index().unwrap_or(0));
        let owner = &mut self.collections[index];
        let name = match name.trim() {
            "" => archive::automatic_character_name(owner),
            name => name.to_owned(),
        };
        let character = Character::new(&name, dna);
        let id = character.id.clone();
        owner.characters.push(character);
        if select {
            self.open = owner.name.clone();
            self.all = false;
            self.picked = None;
            self.select(Some(id.clone()), tx);
        }
        self.save(tx, move |s, saved, tx| {
            if saved {
                return then(s, Some(id), tx);
            }
            s.take_character(&id);
            if s.selected.as_ref() == Some(&id) {
                s.select(None, tx);
            }
            if let Some(sample) = sample {
                s.return_to_sample(sample, tx);
            }
            then(s, None, tx);
        });
    }

    pub fn create_character(&mut self, tx: &mut Tx) {
        let Some(Dialog::NewCharacter {
            name,
            portrait,
            dna,
        }) = &mut self.dialog
        else {
            return;
        };
        let name = name.text.trim().to_owned();
        if name.is_empty() {
            return tx.focus("dialog-name", true);
        }
        let (portrait, dna) = (portrait.take(), dna.take());
        self.dialog = None;
        let open = self.open.clone();
        let text = dna.clone().unwrap_or_default();
        self.add_character(&name, &text, &open, true, tx, move |s, id, tx| {
            let Some(id) = id else {
                let error = "The new character could not be saved. No record was added.";
                return s.inform(error, tx);
            };
            let message = match (portrait, dna) {
                (Some(source), _) if s.dialog.is_none() => {
                    s.start_crop(source, id);
                    "Record created. Position the clipboard portrait."
                }
                (None, Some(_)) => "Record created with clipboard DNA.",
                _ => "Record created. Add a portrait when ready.",
            };
            s.done(message, tx);
        });
    }

    pub fn new_character(&mut self, portrait: Option<Source>, dna: Option<String>) {
        self.popup = None;
        let name = TextEdit::default();
        self.dialog = Some(Dialog::NewCharacter {
            name,
            portrait,
            dna,
        });
    }

    pub fn create_collection(&mut self, tx: &mut Tx) {
        let Some(Dialog::NewCollection { name }) = &self.dialog else {
            return;
        };
        let name = name.text.trim().to_owned();
        if let Err(problem) = self.check_new_name(&name, None) {
            return self.reject_name(problem, tx);
        }
        let sample = self.leave_sample();
        self.collections.push(Collection::new(name.as_str()));
        self.dialog = None;
        self.show_collection(&name, tx);
        self.save(tx, move |s, saved, tx| {
            if saved {
                s.done("Collection created.", tx);
            } else if let Some(sample) = sample {
                s.collections.retain(|c| c.name != name);
                s.return_to_sample(sample, tx);
            }
        });
    }

    pub fn rename_collection_dialog(&mut self) {
        if self.is_sample() {
            return;
        }
        if let Some(name) = self.collection().map(|c| c.name.clone()) {
            self.dialog = Some(Dialog::RenameCollection {
                name: TextEdit::new(name),
            });
        }
    }

    pub fn rename_collection(&mut self, old: &str, new: &str, tx: &mut Tx) -> Result<(), String> {
        self.check_new_name(new, Some(old))?;
        let Some(index) = self.collections.iter().position(|c| c.name == old) else {
            return Ok(());
        };
        let modified = self.collections[index].modified.replace(now());
        self.collections[index].name = new.to_owned();
        if self.open == old {
            self.open = new.to_owned();
        }
        self.dock_collection_renamed(old, new);
        let (old, new) = (old.to_owned(), new.to_owned());
        self.save(tx, move |s, saved, tx| {
            if saved {
                return s.done("Collection renamed.", tx);
            }
            /* The old name can have been taken since. */
            let old = s.free_collection_name(&old);
            if let Some(collection) = s.collections.iter_mut().find(|c| c.name == new) {
                collection.name = old.clone();
                collection.modified = modified;
            }
            if s.open == new {
                s.open = old.clone();
            }
            s.dock_collection_renamed(&new, &old);
        });
        Ok(())
    }

    pub fn confirm_rename_collection(&mut self, tx: &mut Tx) {
        let Some(Dialog::RenameCollection { name }) = &self.dialog else {
            return;
        };
        let (old, new) = (self.open.clone(), name.text.trim().to_owned());
        match self.rename_collection(&old, &new, tx) {
            Ok(()) => self.dialog = None,
            Err(problem) => self.reject_name(problem, tx),
        }
    }

    pub fn start_rename_collection(&mut self, tx: &mut Tx) {
        if self.is_sample() || self.all {
            return;
        }
        if let Some(name) = self.collection().map(|c| c.name.clone()) {
            let edit = TextEdit::new(name.as_str());
            self.rename = Some(Rename::Collection { name, edit });
            tx.focus("rename-collection", false);
        }
    }

    pub fn start_rename_character(&mut self, tx: &mut Tx) {
        if self.is_sample() {
            return;
        }
        if let Some(character) = self.selected_character() {
            let (id, edit) = (character.id.clone(), TextEdit::new(character.name.as_str()));
            self.rename = Some(Rename::Character { id, edit });
            tx.focus("rename-character", false);
        }
    }

    pub fn cancel_rename(&mut self) {
        self.rename = None;
    }

    /// Takes the name over when the field is left or Enter is pressed.
    pub fn finish_rename(&mut self, tx: &mut Tx) {
        match self.rename.take() {
            Some(Rename::Collection { name, edit }) => {
                let new = edit.text.trim().to_owned();
                if new == name {
                    return;
                }
                if let Err(problem) = self.rename_collection(&name, &new, tx) {
                    let empty = "Collection name cannot be empty.";
                    self.inform(
                        if problem.is_empty() {
                            empty.into()
                        } else {
                            problem
                        },
                        tx,
                    );
                    self.rename = Some(Rename::Collection { name, edit });
                    tx.focus("rename-collection", false);
                }
            }
            Some(Rename::Character { id, edit }) => {
                let new = edit.text.trim().to_owned();
                if new.is_empty() {
                    self.inform("Character name cannot be empty.", tx);
                    self.rename = Some(Rename::Character { id, edit });
                    tx.focus("rename-character", false);
                } else if self.character(&id).is_some_and(|c| c.name != new) {
                    self.rename_character(&id, new, tx);
                }
            }
            None => {}
        }
    }

    fn rename_character(&mut self, id: &str, name: String, tx: &mut Tx) {
        self.change_character(id, "Character record renamed.", tx, move |c| c.name = name);
    }

    /// Changes one character and saves it.
    fn change_character(
        &mut self,
        id: &str,
        message: &'static str,
        tx: &mut Tx,
        change: impl FnOnce(&mut Character),
    ) {
        let Some(character) = self.character_mut(id) else {
            return;
        };
        change(character);
        character.modified = Some(now());
        self.save(tx, move |s, saved, tx| {
            if saved {
                s.done(message, tx);
            }
        });
    }

    /// Takes over what was entered in a dialog. The dialog stays open if its character is gone.
    fn finish_dialog(
        &mut self,
        id: &str,
        message: &'static str,
        tx: &mut Tx,
        change: impl FnOnce(&mut Character),
    ) {
        if self.character(id).is_none() {
            return self.inform(GONE, tx);
        }
        self.dialog = None;
        self.change_character(id, message, tx, change);
    }

    pub fn confirm_manage(&mut self, tx: &mut Tx) {
        let Some(Dialog::Manage { character, name }) = &self.dialog else {
            return;
        };
        let (id, name) = (character.clone(), name.text.trim().to_owned());
        if name.is_empty() {
            return tx.focus("dialog-name", true);
        }
        self.finish_dialog(&id, "Character record renamed.", tx, |c| c.name = name);
    }

    pub fn manage(&mut self) {
        self.popup = None;
        if let Some(character) = self.selected_character() {
            self.dialog = Some(Dialog::Manage {
                character: character.id.clone(),
                name: TextEdit::new(character.name.as_str()),
            });
        }
    }

    /// Saves the title when its field loses focus or another character is opened.
    pub fn commit_title(&mut self, tx: &mut Tx) {
        let title = self.title.edit.text.trim().to_owned();
        let id = self.title.id.clone();
        if self.is_sample() || self.character(&id).is_none_or(|c| c.title == title) {
            return;
        }
        let message = if title.is_empty() {
            "Character title removed."
        } else {
            "Character title saved."
        };
        self.change_character(&id, message, tx, move |c| c.title = title);
    }

    pub fn reset_title(&mut self) {
        let title = self
            .character(&self.title.id)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        self.title.edit.replace_text(title);
    }

    pub fn edit_notes(&mut self, tx: &mut Tx) {
        self.popup = None;
        match self.selected_character() {
            Some(character) => {
                self.dialog = Some(Dialog::Notes {
                    character: character.id.clone(),
                    text: TextEdit::new(character.note.as_str()),
                })
            }
            None => self.inform("Choose a character before editing notes.", tx),
        }
    }

    pub fn save_notes(&mut self, tx: &mut Tx) {
        let Some(Dialog::Notes { character, text }) = &self.dialog else {
            return;
        };
        let (id, note) = (character.clone(), text.text.trim().to_owned());
        self.finish_dialog(&id, "Notes and tags saved.", tx, |c| {
            c.tags = note_tags(&note);
            c.note = note;
        });
    }

    pub fn save_dna(&mut self, tx: &mut Tx) {
        let Some(Dialog::Dna {
            character, text, ..
        }) = &self.dialog
        else {
            return;
        };
        let (id, dna) = (character.clone(), text.text.to_string());
        self.finish_dialog(&id, "DNA saved to the archive.", tx, |c| c.dna = dna);
    }

    pub fn save_appearance(&mut self, tx: &mut Tx) {
        let Some(Dialog::Appearance(edited)) = &self.dialog else {
            return;
        };
        let colors = ColorField::ALL.map(|field| edited.color(field));
        let id = edited.character.clone();
        let message = match (self.is_sample(), colors.iter().any(Option::is_some)) {
            (true, _) => "Preview appearance updated for this session.",
            (false, true) => "Character appearance saved.",
            (false, false) => "Character appearance reset.",
        };
        self.finish_dialog(&id, message, tx, |c| {
            [c.name_color, c.title_color, c.title_glow_color] = colors;
        });
    }

    pub fn ask_delete_collection(&mut self, tx: &mut Tx) {
        self.popup = None;
        if self.is_sample() || self.collection().is_none() {
            return;
        }
        if self.collections.len() == 1 {
            return self.inform("The last collection cannot be deleted.", tx);
        }
        self.dialog = Some(Dialog::DeleteCollection);
    }

    pub fn ask_delete_collections(&mut self, tx: &mut Tx) {
        self.popup = None;
        let count = self
            .picked_collections
            .as_ref()
            .map_or(0, |picked| picked.len());
        if count == 0 {
            return;
        }
        if count == self.collections.len() {
            return self.inform("At least one collection must remain.", tx);
        }
        self.dialog = Some(Dialog::DeleteCollections);
    }

    pub fn delete_collections(&mut self, names: Vec<String>, tx: &mut Tx) {
        self.dialog = None;
        if names.is_empty() || names.len() >= self.collections.len() {
            return;
        }
        let mut removed = Vec::with_capacity(names.len());
        for name in &names {
            if let Some(index) = self.collections.iter().position(|c| c.name == *name) {
                removed.push((index, self.collections.remove(index)));
            }
        }
        let open = self.open.clone();
        let picked = self.picked_collections.take();
        let next = if names.contains(&open) {
            self.collections[0].name.clone()
        } else {
            open.clone()
        };
        self.show_collection(&next, tx);
        self.save(tx, move |s, saved, tx| {
            if !saved {
                for (index, mut collection) in removed.into_iter().rev() {
                    /* The name can have been taken since. */
                    collection.name = s.free_collection_name(&collection.name);
                    let index = index.min(s.collections.len());
                    s.collections.insert(index, collection);
                }
                if s.open == next && s.selected.is_none() && s.dialog.is_none() {
                    s.show_collection(&open, tx);
                    s.picked_collections = picked;
                }
                return;
            }
            let deleted = match &removed[..] {
                [(_, one)] => format!("Collection \"{}\" deleted", one.name),
                many => format!("{} collections deleted", many.len()),
            };
            let characters = removed.into_iter().flat_map(|(_, c)| c.characters);
            s.finish_deletion(deleted, characters.collect(), tx);
        });
    }

    pub fn ask_delete(&mut self, tx: &mut Tx) {
        self.popup = None;
        if self.picked_collections.is_some() {
            return self.ask_delete_collections(tx);
        }
        if let Some(picked) = &self.picked {
            if !picked.is_empty() {
                self.dialog = Some(Dialog::DeleteCharacters);
            }
            return;
        }
        match self.focus {
            Focus::Collection => self.ask_delete_collection(tx),
            Focus::Portrait if self.variant.is_some() => self.ask_delete_portrait(),
            _ if self.selected_character().is_some() => {
                self.dialog = Some(Dialog::DeleteCharacter);
            }
            _ => self.inform("Select a character before deleting it.", tx),
        }
    }

    pub fn delete_characters(&mut self, ids: Vec<String>, tx: &mut Tx) {
        self.dialog = None;
        let taken: Vec<Taken> = ids
            .iter()
            .filter_map(|id| self.take_character(id))
            .collect();
        if taken.is_empty() {
            return;
        }
        let (open, selected) = (self.open.clone(), self.selected.clone());
        let picked = self.picked.is_some();
        self.select(None, tx);
        self.save(tx, move |s, saved, tx| {
            if !saved {
                s.put_back(taken);
                if s.open == open && s.selected.is_none() && s.dialog.is_none() {
                    s.select(selected, tx);
                }
                return;
            }
            let deleted = if picked {
                s.picked = None;
                format!("{} character{} deleted", taken.len(), plural(taken.len()))
            } else {
                "Character record deleted".to_owned()
            };
            let characters = taken.into_iter().map(|taken| taken.character);
            s.finish_deletion(deleted, characters.collect(), tx);
        });
    }

    /// Forgets everything else about characters that are deleted for good.
    fn finish_deletion(&mut self, deleted: String, characters: Vec<Character>, tx: &mut Tx) {
        self.done(format!("{deleted}."), tx);
        let gone = |id: &String| characters.iter().any(|character| character.id == *id);
        if self.settings.favorites.iter().any(gone) {
            let ids: Vec<String> = characters.iter().map(|c| c.id.clone()).collect();
            self.change_settings(tx, |settings| {
                settings.favorites.retain(|id| !ids.contains(id));
            });
        }
        let images = characters.into_iter().flat_map(|c| c.images).collect();
        self.delete_unused(images, move |s, left, tx| {
            if left > 0 {
                let files = format!("{left} portrait file{}", plural(left));
                s.inform(format!("{deleted}, but {files} could not be removed."), tx);
            }
        });
    }

    pub fn ask_transfer(&mut self, ids: Vec<String>, tx: &mut Tx) {
        self.popup = None;
        if self.is_sample() || ids.is_empty() {
            return;
        }
        let other = self
            .collections
            .iter()
            .find(|c| c.name != self.open)
            .map(|c| c.name.clone());
        match other {
            Some(to) => {
                self.dialog = Some(Dialog::Transfer {
                    ids,
                    to,
                    choosing: false,
                })
            }
            None => self.inform("Create another collection before moving a record.", tx),
        }
    }

    pub fn transfer(&mut self, copy: bool, tx: &mut Tx) {
        let Some(Dialog::Transfer { ids, to, .. }) = &self.dialog else {
            return;
        };
        let (ids, to) = (ids.clone(), to.clone());
        self.dialog = None;
        let from = self.open_index();
        let target = self.collections.iter().position(|c| c.name == to);
        let (Some(from), Some(target)) = (from, target) else {
            return;
        };
        let chosen = self.collections[from].characters.iter();
        let chosen: Vec<Character> = chosen.filter(|c| ids.contains(&c.id)).cloned().collect();
        let count = chosen.len();
        if count == 0 || from == target {
            return;
        }
        let (open, selected) = (self.open.clone(), self.selected.clone());
        let mut picked = None;
        let mut taken = Vec::new();
        let mut copies = Vec::new();
        if copy {
            copies = chosen.iter().map(copied).collect();
            self.collections[target].characters.extend(copies.clone());
        } else {
            let ids = chosen.iter().map(|c| &c.id);
            taken = ids.filter_map(|id| self.take_character(id)).collect();
            self.collections[target].characters.extend(chosen);
            self.select(None, tx);
            picked = self.picked.take();
        }
        self.save(tx, move |s, saved, tx| {
            if !saved {
                for copy in copies {
                    s.take_character(&copy.id);
                }
                let undone = !taken.is_empty();
                s.put_back(taken);
                if undone && s.open == open && s.selected.is_none() && s.picked.is_none() {
                    s.select(selected, tx);
                    s.picked = picked;
                }
                return;
            }
            let what = if count == 1 {
                "Record".into()
            } else {
                format!("{count} records")
            };
            let verb = if copy { "copied" } else { "moved" };
            s.done(format!("{what} {verb} to {to}."), tx);
        });
    }

    pub fn duplicate_character(&mut self, tx: &mut Tx) {
        self.popup = None;
        let Some(source) = self.selected_character().cloned() else {
            return self.inform("Select a character before duplicating it.", tx);
        };
        if self.is_sample() {
            return;
        }
        self.dialog = None;
        let (owner, data_dir) = (self.open.clone(), self.data_dir.clone());
        let original = source.id.clone();
        let copy = move || {
            let name = format!("{} (Copy)", source.name);
            archive::duplicate_character(&data_dir, &source, &name)
        };
        self.in_background(copy, move |s, result, tx| {
            let duplicate = match result {
                Ok(duplicate) => duplicate,
                Err(error) => return s.inform(error, tx),
            };
            let (id, images) = (duplicate.id.clone(), duplicate.images.clone());
            let Some(index) = s.home_of(Some(&original), &owner) else {
                s.delete_unused(images, |_, _, _| {});
                let error = "The source collection no longer exists. The duplicated portrait files were removed.";
                return s.inform(error, tx);
            };
            let owner = s.collections[index].name.clone();
            s.collections[index].characters.push(duplicate);
            if !s.all && s.dialog.is_none() && s.selected.as_ref() == Some(&original) {
                s.select(Some(id.clone()), tx);
            }
            s.save(tx, move |s, saved, tx| {
                if saved {
                    return s.done(format!("Character record duplicated in {owner}."), tx);
                }
                s.take_character(&id);
                if s.selected.as_ref() == Some(&id) {
                    s.select(Some(original), tx);
                }
                s.delete_unused(images, |_, _, _| {});
            });
        });
    }

    pub fn duplicate_collection(&mut self, tx: &mut Tx) {
        self.popup = None;
        let _ = tx;
        if self.is_sample() {
            return;
        }
        let Some(source) = self.collection().cloned() else {
            return;
        };
        let name = self.free_collection_name(&format!("{} Copy", source.name));
        let (original, data_dir) = (source.name.clone(), self.data_dir.clone());
        let first = source.characters.first().map(|c| c.id.clone());
        let copy = move || archive::duplicate_collection(&data_dir, &source, &name);
        self.in_background(copy, move |s, result, tx| {
            let mut duplicate = match result {
                Ok(duplicate) => duplicate,
                Err(error) => return s.inform(error, tx),
            };
            /* Another collection can have taken the name while the portraits were copied. */
            duplicate.name = s.free_collection_name(&duplicate.name);
            let name = duplicate.name.clone();
            let images: Vec<String> = duplicate
                .characters
                .iter()
                .flat_map(|c| c.images.clone())
                .collect();
            let source = s.home_of(first.as_deref(), &original);
            let original = source.map_or(original, |index| s.collections[index].name.clone());
            let index = source.map_or(s.collections.len(), |index| index + 1);
            s.collections.insert(index, duplicate);
            if s.dialog.is_none() {
                s.show_collection(&name, tx);
            }
            s.save(tx, move |s, saved, tx| {
                if saved {
                    return s.done(format!("Collection \"{name}\" created."), tx);
                }
                s.collections.retain(|c| c.name != name);
                if s.open == name {
                    s.show_collection(&original, tx);
                }
                s.delete_unused(images, |_, _, _| {});
            });
        });
    }

    /// The collection of this character, or else the one with this name. Names can change while
    /// something runs in the background.
    fn home_of(&self, id: Option<&str>, name: &str) -> Option<usize> {
        let place = id.and_then(|id| self.find(id));
        place
            .map(|place| place.collection)
            .or_else(|| self.collections.iter().position(|c| c.name == name))
    }

    pub fn has_room_for_portrait(&self, id: &str) -> bool {
        self.character(id)
            .is_some_and(|c| c.images.len() < MAX_PORTRAITS)
    }
}
