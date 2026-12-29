//! Which characters are shown, in which order, and which one is open.

use std::collections::BTreeSet;

use archive::{Character, Collection, SortMode};
use rune::{PointerPress, Tx};

use super::{ContextTarget, Focus, Gallery, Popup, QuickTab, TitleField};
use crate::ui::wave;
use crate::windows::compare_names;

/// Where a character is: the collection and the position in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub collection: usize,
    pub index: usize,
}

impl Gallery {
    pub fn open_index(&self) -> Option<usize> {
        let found = self.collections.iter().position(|c| c.name == self.open);
        found.or((!self.collections.is_empty()).then_some(0))
    }

    pub fn has_collection(&self, name: &str) -> bool {
        self.collections.iter().any(|c| c.name == name)
    }

    pub fn collection(&self) -> Option<&Collection> {
        self.open_index().map(|index| &self.collections[index])
    }

    pub fn find(&self, id: &str) -> Option<Place> {
        self.collections
            .iter()
            .enumerate()
            .find_map(|(collection, c)| {
                let index = c
                    .characters
                    .iter()
                    .position(|character| character.id == id)?;
                Some(Place { collection, index })
            })
    }

    pub fn at(&self, place: Place) -> &Character {
        &self.collections[place.collection].characters[place.index]
    }

    pub fn character(&self, id: &str) -> Option<&Character> {
        self.find(id).map(|place| self.at(place))
    }

    pub fn character_mut(&mut self, id: &str) -> Option<&mut Character> {
        let place = self.find(id)?;
        Some(&mut self.collections[place.collection].characters[place.index])
    }

    pub fn selected_character(&self) -> Option<&Character> {
        self.character(self.selected.as_deref()?)
    }

    /// Every character of the open collection, or of all of them.
    pub fn shown_places(&self) -> Vec<Place> {
        let range = match (self.all, self.open_index()) {
            (true, _) => 0..self.collections.len(),
            (false, Some(index)) => index..index + 1,
            (false, None) => 0..0,
        };
        range
            .flat_map(|collection| {
                (0..self.collections[collection].characters.len())
                    .map(move |index| Place { collection, index })
            })
            .collect()
    }

    /// What is left of them after search and filters, sorted. A card that is being dragged is
    /// already where it would be dropped.
    pub fn visible(&self) -> Vec<Place> {
        let mut places = self.shown_places();
        let query = self.query.text.trim().to_lowercase();
        let wanted_tags = query
            .strip_prefix("tags:")
            .or_else(|| query.strip_prefix("tag:"))
            .map(|list| {
                let tags = list.split(',').map(|tag| tag.trim().to_owned());
                tags.filter(|tag| !tag.is_empty()).collect::<Vec<_>>()
            });
        places.retain(|&place| {
            let character = self.at(place);
            let has_tag = |tag: &String| character.tags.iter().any(|t| t.to_lowercase() == *tag);
            let found = match &wanted_tags {
                Some(wanted) => wanted.iter().all(has_tag),
                None if query.is_empty() => true,
                None => {
                    let tags = character.tags.join(" ");
                    format!("{} {} {tags}", character.name, character.title)
                        .to_lowercase()
                        .contains(&query)
                }
            };
            found
                && (!self.filters.without_dna || character.is_draft())
                && (!self.filters.favorites || self.is_favorite(&character.id))
                && self.filters.tags.iter().all(has_tag)
        });
        match self.sort {
            SortMode::Custom => {}
            SortMode::Name => {
                places.sort_by(|&a, &b| compare_names(&self.at(a).name, &self.at(b).name));
            }
            SortMode::Oldest => places.sort_by_key(|&place| self.at(place).created.unwrap_or(0)),
            SortMode::Recent => places.sort_by_key(|&place| {
                let character = self.at(place);
                let modified = character.modified.filter(|&time| time != 0);
                std::cmp::Reverse(modified.or(character.created).unwrap_or(0))
            }),
        }
        if let Some(moved) = self.reorder.as_ref().and_then(|r| r.character_slot()) {
            let from = places
                .iter()
                .position(|&place| self.at(place).id == moved.0);
            if let Some(from) = from {
                let place = places.remove(from);
                places.insert(moved.1.min(places.len()), place);
            }
        }
        places
    }

    pub fn visible_ids(&self) -> Vec<String> {
        self.visible()
            .into_iter()
            .map(|place| self.at(place).id.clone())
            .collect()
    }

    pub fn available_tags(&self) -> Vec<String> {
        let tags = self
            .shown_places()
            .into_iter()
            .flat_map(|place| self.at(place).tags.clone());
        let tags: BTreeSet<String> = tags
            .map(|tag| tag.trim().to_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect();
        let mut tags: Vec<String> = tags.into_iter().collect();
        tags.sort_by(|a, b| compare_names(a, b));
        tags
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.settings
            .favorites
            .iter()
            .any(|favorite| favorite == id)
    }

    pub fn toggle_favorite(&mut self, id: &str, tx: &mut Tx) {
        self.change_settings(tx, |settings| {
            let count = settings.favorites.len();
            settings.favorites.retain(|favorite| favorite != id);
            if settings.favorites.len() == count {
                settings.favorites.push(id.to_owned());
            }
        });
    }

    /// Forgets the selection, or selects another character from the start. What is being typed
    /// is taken over first, because its field can go before it notices that it is left.
    pub fn select(&mut self, id: Option<String>, tx: &mut Tx) {
        self.commit_title(tx);
        self.finish_rename(tx);
        self.rename = None;
        if let Some(place) = id.as_deref().and_then(|id| self.find(id)) {
            self.open = self.collections[place.collection].name.clone();
            let character = self.at(place);
            self.title = TitleField {
                id: character.id.clone(),
                edit: rune::TextEdit::new(character.title.as_str()),
            };
        }
        self.selected = id;
        self.wave = None;
        if self.selected.is_some() {
            wave::prepare(tx);
        }
        self.focus = Focus::Character;
        self.variant = None;
        self.quick_tab = QuickTab::Overview;
        self.sync_dock();
    }

    pub fn close_quick_look(&mut self, tx: &mut Tx) {
        self.popup = None;
        let id = self.selected.clone();
        self.select(None, tx);
        if let Some(id) = id {
            tx.return_focus(format!("card-{id}"), false);
        }
    }

    /// Opens the previous or next of the visible characters.
    pub fn step_quick_look(&mut self, forward: bool, tx: &mut Tx) {
        let ids = self.visible_ids();
        let current = self
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|x| x == id));
        let next = match current {
            Some(index) if forward => index + 1,
            Some(index) => index.wrapping_sub(1),
            None => return,
        };
        if let Some(id) = ids.get(next) {
            self.stepped_forward = forward;
            tx.scroll_into_view(format!("card-{id}"));
            self.select(Some(id.clone()), tx);
        }
    }

    /// Goes to the search field, which Quick Look would cover.
    pub fn search(&mut self, tx: &mut Tx) {
        self.popup = None;
        if self.selected.is_some() {
            self.select(None, tx);
        }
        tx.focus("search", false);
    }

    pub fn clear_filters(&mut self) {
        self.filters = Default::default();
    }

    pub fn show_collection(&mut self, name: &str, tx: &mut Tx) {
        /* The click that opens a collection can also end its renaming. Then it has a new name
        already, and it was open before. */
        if !self.has_collection(name) {
            return;
        }
        self.all = false;
        self.open = name.to_owned();
        self.select(None, tx);
        self.clear_filters();
        self.popup = None;
        self.picked = None;
        self.picked_collections = None;
        self.sort = self
            .collection()
            .and_then(|c| c.sort_mode)
            .unwrap_or(SortMode::Recent);
        tx.scroll_to_instant("library", 0.0, 0.0);
    }

    pub fn show_all(&mut self, tx: &mut Tx) {
        self.all = true;
        self.select(None, tx);
        self.clear_filters();
        self.popup = None;
        self.picked = None;
        self.picked_collections = None;
        self.sort = SortMode::Recent;
        tx.scroll_to_instant("library", 0.0, 0.0);
    }

    pub fn set_sort(&mut self, mode: SortMode, tx: &mut Tx) {
        self.popup = None;
        self.sort = if self.all && mode == SortMode::Custom {
            SortMode::Recent
        } else {
            mode
        };
        if self.all || self.is_sample() {
            return;
        }
        let sort = self.sort;
        if let Some(index) = self.open_index() {
            self.collections[index].sort_mode = Some(sort);
            self.save(tx, |_, _, _| {});
        }
    }

    /// Starts choosing several characters, with the one that is open already chosen.
    pub fn pick(&mut self, id: &str, tx: &mut Tx) {
        if self.all || self.is_sample() {
            return;
        }
        let mut picked = match self.picked.take() {
            Some(picked) => picked,
            None => {
                let open = self.selected.clone();
                self.select(None, tx);
                self.picked_collections = None;
                open.into_iter().collect()
            }
        };
        if !picked.remove(id) {
            picked.insert(id.to_owned());
        }
        self.picked = Some(picked);
    }

    pub fn start_picking(&mut self, tx: &mut Tx) {
        if self.all || self.is_sample() || self.visible().is_empty() {
            return;
        }
        self.select(None, tx);
        self.popup = None;
        self.picked_collections = None;
        self.picked = Some(BTreeSet::new());
    }

    /// Chooses everything that is shown, or nothing of it if all of it was chosen.
    pub fn pick_shown(&mut self) {
        let shown = self.visible_ids();
        let Some(picked) = &mut self.picked else {
            return;
        };
        if shown.iter().all(|id| picked.contains(id)) {
            shown.iter().for_each(|id| {
                picked.remove(id);
            });
        } else {
            picked.extend(shown);
        }
    }

    pub fn pick_collection(&mut self, name: &str, tx: &mut Tx) {
        if self.is_sample() {
            return;
        }
        let mut picked = self.picked_collections.take().unwrap_or_else(|| {
            self.select(None, tx);
            self.picked = None;
            BTreeSet::new()
        });
        self.focus = Focus::Collection;
        if !picked.remove(name) {
            picked.insert(name.to_owned());
        }
        self.picked_collections = Some(picked);
    }

    /// Opens a menu or closes it again. The keyboard goes on with the element `first` in it.
    pub fn open_popup(&mut self, popup: Popup, first: &str, tx: &mut Tx) {
        if self.popup.as_ref() == Some(&popup) {
            self.popup = None;
        } else {
            self.popup = Some(popup);
            tx.focus(first, tx.by_keys());
        }
    }

    /// Opens the menu of a right click or of the Menu key on the element `from`.
    pub fn open_context_menu(
        &mut self,
        on: ContextTarget,
        from: String,
        at: PointerPress,
        tx: &mut Tx,
    ) {
        let first = match on {
            ContextTarget::Collection(_) => "context-rename",
            ContextTarget::Collections => "context-delete",
            ContextTarget::Characters => "context-transfer",
            ContextTarget::Character(_) => "context-manage",
        };
        let (x, y) = (at.x, at.y);
        self.popup = Some(Popup::Context { x, y, on, from });
        tx.focus(first, tx.by_keys());
    }
}
