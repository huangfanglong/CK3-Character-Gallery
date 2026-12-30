//! Up to four characters side by side.

use std::collections::HashMap;

use rune::Tx;

use super::{Gallery, Place};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComparisonTab {
    #[default]
    Portraits,
    Dna,
}

pub struct Comparison {
    pub ids: Vec<String>,
    pub expanded: bool,
    pub tab: ComparisonTab,
    pub zoom: f32,
    pub variants: HashMap<String, usize>,
}

impl Default for Comparison {
    fn default() -> Self {
        Comparison {
            ids: Vec::new(),
            expanded: false,
            tab: ComparisonTab::default(),
            zoom: 1.0,
            variants: HashMap::new(),
        }
    }
}

impl Gallery {
    /// The compared characters that still exist.
    pub fn compared(&self) -> Vec<Place> {
        self.comparison
            .ids
            .iter()
            .filter_map(|id| self.find(id))
            .collect()
    }

    pub fn toggle_comparison(&mut self, id: &str, tx: &mut Tx) {
        self.popup = None;
        if self.find(id).is_none() {
            return;
        }
        let left: Vec<String> = self
            .compared()
            .into_iter()
            .map(|place| self.at(place).id.clone())
            .collect();
        self.comparison.ids = left;
        if self.comparison.ids.iter().any(|compared| compared == id) {
            return self.remove_from_comparison(id);
        }
        if self.comparison.ids.len() >= 4 {
            let full = "Comparison is limited to four records. Remove one to add another.";
            return self.inform(full, tx);
        }
        self.comparison.ids.push(id.to_owned());
        if self.comparison.ids.len() == 2 {
            self.comparison.expanded = true;
        }
        if self.comparison.expanded {
            /* Now Escape closes it. */
            tx.focus("compare-collapse", false);
        }
    }

    pub fn remove_from_comparison(&mut self, id: &str) {
        self.comparison.ids.retain(|compared| compared != id);
        self.comparison.variants.remove(id);
        if self.comparison.ids.len() < 2 {
            self.comparison.expanded = false;
        }
    }

    pub fn clear_comparison(&mut self) {
        self.comparison = Comparison::default();
    }

    pub fn zoom_comparison(&mut self, steps: f32) {
        self.comparison.zoom = (self.comparison.zoom + steps * 0.25).clamp(1.0, 3.0);
    }
}
