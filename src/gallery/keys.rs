//! Keyboard shortcuts.

use rune::{Key, KeyEvent, Tx};

use super::{Dialog, Focus, Gallery};

/// Hears every key before anything that has the focus. True when the key is used up.
pub fn on_key(s: &mut Gallery, event: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(s.dialog, Some(Dialog::LiveLinkConsent)) {
        /* The question about the link needs an answer first. */
        return event.key == Key::Escape;
    }
    let typing = tx.text_focused();
    let comparing = in_comparison(tx);
    let dialog = s.dialog.is_some();
    let naming = matches!(s.dialog, Some(Dialog::NewCharacter { .. }));
    let capturing = matches!(s.dialog, Some(Dialog::Crop(_) | Dialog::Capture(_)));
    match &event.key {
        Key::Command('v') if naming || (typing && !dialog) => {
            /* The field takes the text itself, but it cannot take a picture. */
            s.paste_picture_only(tx);
            return false;
        }
        Key::Command('v') if !dialog => s.paste(tx),
        Key::Command('c') if !typing && !dialog => {
            if s.selected_character().is_none_or(|c| c.dna.is_empty()) {
                return false;
            }
            s.copy_dna(tx);
        }
        Key::Command('n') if !capturing => s.new_character(None, None),
        Key::Command('f') if !dialog => s.search(tx),
        Key::Command('s') => match s.dialog {
            Some(Dialog::Dna { .. }) => s.save_dna(tx),
            Some(Dialog::Notes { .. }) => s.save_notes(tx),
            _ => s.save_now(tx),
        },
        /* The editor does this itself while it has the keyboard. */
        Key::Command(key @ ('z' | 'y'))
            if !typing && matches!(s.dialog, Some(Dialog::Dna { .. })) =>
        {
            s.undo_dna(*key == 'y' || event.mods.shift, tx);
        }
        Key::Command('d') if !typing && !dialog => s.duplicate_character(tx),
        Key::Command('e') if !dialog => s.choose_export(tx),
        Key::Left | Key::Right if !typing && !dialog && !comparing && s.selected.is_some() => {
            s.step_quick_look(event.key == Key::Right, tx);
        }
        Key::Function(2) if !typing && !dialog && !comparing => s.manage(),
        Key::Delete if !typing && !dialog && !comparing => s.ask_delete(tx),
        Key::Escape => return escape(s, tx),
        _ => return false,
    }
    true
}

fn in_comparison(tx: &Tx) -> bool {
    tx.focused().is_some_and(|key| key.contains("compare"))
}

/// Closes what is in front, one thing at a time.
fn escape(s: &mut Gallery, tx: &mut Tx) -> bool {
    if let Some(Dialog::Transfer { choosing, .. }) = &mut s.dialog
        && *choosing
    {
        *choosing = false;
        tx.return_focus("transfer-target", false);
    } else if let Some(Dialog::Capture(window)) = &mut s.dialog
        && window.choosing_hotkey
    {
        window.choosing_hotkey = false;
        tx.return_focus("capture-hotkey", false);
    } else if s.dialog.is_some() {
        s.close_dialog(tx);
    } else if s.rename.is_some() {
        s.cancel_rename();
        tx.blur();
    } else if s.popup.is_some() {
        s.popup = None;
    } else if s.reorder.is_some() {
        return false;
    } else if s.picked.is_some() {
        s.picked = None;
    } else if s.picked_collections.is_some() {
        s.picked_collections = None;
    } else if in_comparison(tx) && s.comparison.expanded {
        s.comparison.expanded = false;
    } else if tx.focused().is_some_and(|key| key.ends_with("quick-title")) {
        s.reset_title();
        tx.blur();
    } else if s.selected.is_some() {
        s.close_quick_look(tx);
    } else {
        return false;
    }
    true
}

impl Gallery {
    pub fn close_dialog(&mut self, tx: &mut Tx) {
        if let Some(Dialog::Capture(_)) = &self.dialog {
            return self.close_capture(tx);
        }
        self.dialog = None;
        if self.focus == Focus::Collection && self.picked_collections.is_none() {
            self.focus = Focus::Character;
        }
    }

    /// The character a right-click meant is the one the menu's actions work on.
    pub fn select_quietly(&mut self, id: &str, tx: &mut Tx) {
        self.select(Some(id.to_owned()), tx);
    }

    pub fn close_menu_then(&mut self, tx: &mut Tx, action: impl FnOnce(&mut Gallery, &mut Tx)) {
        self.popup = None;
        action(self, tx);
    }
}
