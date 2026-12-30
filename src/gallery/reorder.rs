//! Dragging characters and collections into an order of one's own.

use archive::SortMode;
use rune::Tx;

use super::Gallery;

/// The dragged item and the place it would take if it were dropped now.
#[derive(Clone, Debug, PartialEq)]
pub enum Reorder {
    Character { id: String, slot: Option<usize> },
    Collection { name: String, slot: Option<usize> },
}

impl Reorder {
    pub fn character_slot(&self) -> Option<(&str, usize)> {
        match self {
            Reorder::Character { id, slot } => slot.map(|slot| (id.as_str(), slot)),
            Reorder::Collection { .. } => None,
        }
    }
}

impl Gallery {
    pub fn can_reorder_characters(&self) -> bool {
        !self.all && !self.is_sample() && self.picked.is_none()
    }

    /// The collections the sidebar shows, with a dragged one where it would be dropped.
    pub fn shown_collections(&self) -> Vec<usize> {
        let query = self.collection_query.text.trim().to_lowercase();
        let matches = |&index: &usize| self.collections[index].name.to_lowercase().contains(&query);
        let mut shown: Vec<usize> = (0..self.collections.len()).filter(matches).collect();
        if let Some(Reorder::Collection {
            name,
            slot: Some(slot),
        }) = &self.reorder
        {
            let from = shown
                .iter()
                .position(|&index| self.collections[index].name == *name);
            if let Some(from) = from {
                let moved = shown.remove(from);
                shown.insert((*slot).min(shown.len()), moved);
            }
        }
        shown
    }

    pub fn drag_over(&mut self, slot: usize) {
        match &mut self.reorder {
            Some(Reorder::Character { slot: at, .. } | Reorder::Collection { slot: at, .. }) => {
                *at = Some(slot);
            }
            None => {}
        }
    }

    pub fn cancel_drag(&mut self) {
        self.reorder = None;
    }

    pub fn drop_dragged(&mut self, tx: &mut Tx) {
        match &self.reorder {
            Some(Reorder::Character { .. }) => self.drop_character(tx),
            Some(Reorder::Collection { .. }) => self.drop_collection(tx),
            None => {}
        }
    }

    fn drop_character(&mut self, tx: &mut Tx) {
        let after = self.visible_ids();
        self.reorder = None;
        if after == self.visible_ids() || after.len() < 2 {
            return;
        }
        let Some(index) = self.open_index() else {
            return;
        };
        let collection = &mut self.collections[index];
        /* Characters hidden by a search or a filter keep their places. */
        let mut places: Vec<usize> = Vec::with_capacity(after.len());
        for (place, character) in collection.characters.iter().enumerate() {
            if after.contains(&character.id) {
                places.push(place);
            }
        }
        let mut waiting: Vec<Option<archive::Character>> =
            collection.characters.drain(..).map(Some).collect();
        let mut ordered = Vec::with_capacity(waiting.len());
        let mut next = after.iter();
        for place in 0..waiting.len() {
            let from = if places.contains(&place) {
                let id = next.next();
                waiting.iter().position(|c| c.as_ref().map(|c| &c.id) == id)
            } else {
                Some(place)
            };
            ordered.extend(from.and_then(|from| waiting[from].take()));
        }
        collection.characters = ordered;
        collection.sort_mode = Some(SortMode::Custom);
        self.sort = SortMode::Custom;
        self.save(tx, |s, saved, tx| {
            if saved {
                s.done("Custom order saved.", tx);
            }
        });
    }

    fn drop_collection(&mut self, tx: &mut Tx) {
        let shown = self.shown_collections();
        let Some(Reorder::Collection { name, .. }) = self.reorder.take() else {
            return;
        };
        let Some(to) = shown
            .iter()
            .position(|&index| self.collections[index].name == name)
        else {
            return;
        };
        if shown == self.shown_collections() {
            return;
        }
        /* The search hides the other collections. The dropped one goes before the next one
        that is shown, or behind the last. */
        let before = shown
            .get(to + 1)
            .map(|&index| self.collections[index].name.clone());
        let behind = to
            .checked_sub(1)
            .map(|at| self.collections[shown[at]].name.clone());
        let moved = self.collections.remove(shown[to]);
        let at = |name: &Option<String>| {
            let name = name.as_ref()?;
            self.collections
                .iter()
                .position(|collection| collection.name == *name)
        };
        let index = at(&before).or_else(|| at(&behind).map(|index| index + 1));
        self.collections
            .insert(index.unwrap_or(self.collections.len()), moved);
        self.save(tx, |s, saved, tx| {
            if saved {
                s.done("Collection order saved.", tx);
            }
        });
    }
}
