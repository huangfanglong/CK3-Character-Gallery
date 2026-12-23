//! Pasting pictures and DNA, copying DNA.

use std::path::{Path, PathBuf};

use rune::{ClipboardContent, TextEdit, Tx};

use super::{Dialog, Gallery, Source};

fn is_picture(path: &Path) -> bool {
    let types = ["png", "jpg", "jpeg", "bmp", "gif", "webp"];
    path.extension()
        .is_some_and(|e| types.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// A copied picture file, or the path of one that was copied as text.
fn copied_picture(content: &ClipboardContent) -> Option<PathBuf> {
    if let Some(file) = content.files().iter().find(|file| is_picture(file)) {
        return Some(file.clone());
    }
    let line = content
        .text()
        .lines()
        .find(|line| !line.is_empty() && !line.starts_with('#'))?;
    let path = PathBuf::from(line.trim().trim_matches('"'));
    (path.is_absolute() && is_picture(&path) && path.is_file()).then_some(path)
}

impl Gallery {
    /// Ctrl+V: a picture if there is one, or else DNA.
    pub fn paste(&mut self, tx: &mut Tx) {
        self.read_clipboard(true, tx);
    }

    pub fn paste_picture_only(&mut self, tx: &mut Tx) {
        tx.read_clipboard(|s: &mut Gallery, content, tx| {
            if content.text().is_empty() && !content.is_empty() {
                s.read_clipboard(true, tx);
            }
        });
    }

    pub fn paste_portrait(&mut self, tx: &mut Tx) {
        self.popup = None;
        self.read_clipboard(false, tx);
    }

    /// While a dialog is open, pictures only go to the character it is naming.
    fn takes_pictures(&self) -> bool {
        matches!(self.dialog, None | Some(Dialog::NewCharacter { .. }))
    }

    fn read_clipboard(&mut self, or_dna: bool, tx: &mut Tx) {
        if !self.takes_pictures() {
            return;
        }
        let target = self.selected.clone();
        tx.clipboard_formats(move |_: &mut Gallery, formats, tx| {
            /* Programs that copy a moving picture offer it beside a still one. */
            let gif = formats.into_iter().find(|format| {
                format.eq_ignore_ascii_case("image/gif") || format.eq_ignore_ascii_case("gif")
            });
            tx.read_clipboard(move |s: &mut Gallery, content, tx| {
                let content = content.clone();
                match gif {
                    Some(gif) if copied_picture(&content).is_none() => {
                        tx.read_clipboard_format(gif, move |s: &mut Gallery, bytes, tx| {
                            s.pasted(content, bytes, target, or_dna, tx);
                        });
                    }
                    _ => s.pasted(content, None, target, or_dna, tx),
                }
            });
        });
    }

    fn pasted(
        &mut self,
        content: ClipboardContent,
        gif: Option<Vec<u8>>,
        target: Option<String>,
        or_dna: bool,
        tx: &mut Tx,
    ) {
        let file = copied_picture(&content);
        let image = content.image().map(|image| image.png().to_vec());
        let bytes = gif.filter(|bytes| !bytes.is_empty()).or(image);
        if file.is_none() && bytes.is_none() {
            return match content.text() {
                dna if or_dna && archive::is_valid_dna(dna) => {
                    let dna = dna.to_owned();
                    self.use_dna(&dna);
                }
                _ if !content.files().is_empty() => {
                    self.inform("The copied file is not a supported image.", tx);
                }
                _ if or_dna => {}
                _ => self.inform("The clipboard does not contain an image.", tx),
            };
        }
        let read = move || match (file, bytes) {
            (Some(file), _) => Source::read_file(&file),
            (None, bytes) => Source::read(bytes.unwrap_or_default()),
        };
        self.in_background(read, move |s, source, tx| match (source, &mut s.dialog) {
            (Ok(source), Some(Dialog::NewCharacter { portrait, .. })) => {
                *portrait = Some(source);
            }
            (Ok(source), None) => s.use_source(source, target, tx),
            (Err(error), _) => s.inform(error, tx),
            (Ok(_), _) => {}
        });
    }

    pub fn paste_dna(&mut self, tx: &mut Tx) {
        self.popup = None;
        tx.read_clipboard(|s: &mut Gallery, content, tx| {
            let dna = content.text().to_owned();
            if archive::is_valid_dna(&dna) {
                s.use_dna(&dna);
            } else {
                s.inform("The clipboard does not contain valid CK3 DNA.", tx);
            }
        });
    }

    fn use_dna(&mut self, dna: &str) {
        let dna = dna.trim().to_owned();
        let current = self.selected_character().map(|c| !c.is_draft());
        match current {
            Some(true) if !self.is_sample() => self.dialog = Some(Dialog::ReplaceDna { dna }),
            Some(false) if !self.is_sample() => self.open_workbench(Some(dna)),
            _ => self.new_character(None, Some(dna)),
        }
    }

    /// Opens the DNA editor. Pasted DNA is a first change there, so Undo brings back the old.
    pub fn open_workbench(&mut self, pasted: Option<String>) {
        self.popup = None;
        let Some(character) = self.selected_character() else {
            return;
        };
        let (id, mut text) = (character.id.clone(), TextEdit::new(character.dna.as_str()));
        let confirm = pasted.is_some();
        if let Some(pasted) = pasted {
            text.replace_text_recorded(pasted);
        }
        self.dialog = Some(Dialog::Dna {
            character: id,
            text,
            pasted: confirm,
        });
    }

    pub fn copy_dna(&mut self, tx: &mut Tx) {
        self.popup = None;
        let Some(dna) = self
            .selected_character()
            .filter(|c| !c.dna.is_empty())
            .map(|c| c.dna.clone())
        else {
            return self.inform("This character has no DNA yet.", tx);
        };
        tx.copy_then(dna, |s: &mut Gallery, copied, tx| {
            if copied.is_err() {
                return s.inform("DNA could not be copied to the clipboard.", tx);
            }
            s.wave = Some(tx.clock());
            tx.wake_after(std::time::Duration::from_secs_f64(
                crate::ui::wave::SECONDS + 0.05,
            ));
            s.done("DNA copied to clipboard.", tx);
        });
    }

    /// Takes back the last change in the DNA editor, or repeats it.
    pub fn undo_dna(&mut self, redo: bool, tx: &mut Tx) {
        match &mut self.dialog {
            Some(Dialog::Dna { text, .. }) if redo => text.redo(),
            Some(Dialog::Dna { text, .. }) => text.undo(),
            _ => self.inform(
                "Undo and redo work while you edit DNA in the workbench.",
                tx,
            ),
        }
    }

    pub fn clear_dna(&mut self, tx: &mut Tx) {
        if let Some(Dialog::Dna { text, .. }) = &mut self.dialog {
            text.replace_text_recorded("");
            self.done("DNA editor cleared. Save to keep the change.", tx);
        }
    }

    pub fn homogenize_dna(&mut self, tx: &mut Tx) {
        if let Some(Dialog::Dna { text, .. }) = &mut self.dialog {
            let homogenized = archive::homogenize_dna(&text.text);
            text.replace_text_recorded(homogenized);
            self.done("DNA homogenized. Save to keep the change.", tx);
        }
    }
}
