//! The two larger text editors: DNA and notes.

use rune::{Color, El, ScrollSpec, Span, TextEdit, col, el, row, text, text_input};

use super::dialogs::{corner_close, intro};
use super::icons::*;
use super::theme::*;
use super::widgets::{outline_button, primary_button_with, slim_scroll_bar};
use super::{Metrics, sheet};
use crate::gallery::{Dialog, Gallery};

/// Marks every #tag in a note.
pub fn tag_spans(note: &str) -> Vec<Span> {
    archive::note_tag_ranges(note)
        .map(|range| {
            let span = Span::new(range.start, range.end).color(rgb(0xfff1df));
            Span {
                bg: Some(rgb(0xa94f24)),
                ..span
            }
        })
        .collect()
}

fn title(s: &Gallery, character: &str) -> String {
    let character = s.character(character);
    character.map(|c| c.name.clone()).unwrap_or_default()
}

/// A text that is longer than its editor scrolls inside of it.
fn scrolled(key: &str, editor: El) -> El {
    let page = col()
        .key(key.to_owned())
        .w_full()
        .scroll(ScrollSpec::default())
        .child(editor);
    slim_scroll_bar(page).radius(13.0).clip_rounded(13.0)
}

fn footnote(words: String) -> El {
    text(words).font(font(CAPTION, 400.0)).color(muted())
}

pub fn dna(s: &Gallery, character: &str, edit: &TextEdit, pasted: bool, metrics: &Metrics) -> El {
    let length = edit.text.encode_utf16().count();
    let width = (metrics.width - 40.0).min(1020.0);
    let height = (metrics.height - 250.0).clamp(360.0, 480.0);
    let editor = text_input(edit, mono(READING).lh(READING * 1.65))
        .key("dna-editor")
        .mono_tab_columns(TAB)
        .label("DNA")
        .no_focus_ring()
        .return_inserts_newline(true)
        .w_full()
        .min_h(height)
        .padding(15.0)
        .color(rgb(0xe5e2ee))
        .caret_color(Color::WHITE)
        .selection_color(rgba(0x8f83f0, 0.45))
        .on_edit_opt(|s: &mut Gallery| match &mut s.dialog {
            Some(Dialog::Dna { text, .. }) => Some(text),
            _ => None,
        })
        .on_submit(|s: &mut Gallery, tx| s.save_dna(tx));
    let save = primary_button_with("save-dna", "Save DNA", &CHECK, |s, tx| s.save_dna(tx));
    /* Enter saves pasted DNA. */
    let (editor, save) = if pasted {
        (editor, save.autofocus())
    } else {
        (editor.autofocus(), save)
    };
    let editor = scrolled("dna-scroll", editor)
        .h(height)
        .fill(rgb(0x20202a))
        .border(
            1.0,
            if edit.focused {
                accent()
            } else {
                rgb(0x35343f)
            },
        );
    let actions = row()
        .gap(8.0)
        .child(outline_button("clear-dna", "Clear DNA", |s, tx| {
            s.clear_dna(tx)
        }))
        .child(
            outline_button("homogenize-dna", "Homogenize DNA", |s, tx| {
                s.homogenize_dna(tx)
            })
            .help("Copy each first allele value and count into the second allele"),
        )
        .child(save);
    sheet(width, 28.0)
        .child(corner_close())
        .child(intro("DNA WORKBENCH", &title(s, character), None))
        .child(editor)
        .child(
            row()
                .w_full()
                .mt(12.0)
                .gap(16.0)
                .items_center()
                .justify_between()
                .child(footnote(format!("Raw CK3 DNA · {length} characters")))
                .child(actions),
        )
}

pub fn notes(s: &Gallery, character: &str, edit: &TextEdit) -> El {
    let count = archive::note_tags(&edit.text).len();
    let editor = text_input(edit, font(READING, 400.0).lh(READING * 1.6))
        .key("note-editor")
        .label("Notes")
        .autofocus()
        .no_focus_ring()
        .return_inserts_newline(true)
        .spellcheck(true)
        .w_full()
        .min_h(190.0)
        .padding(14.0)
        .color(rgb(0x4f505c))
        .caret_color(ink())
        .selection_color(selected_text())
        .placeholder("Add notes or #tags…", faint())
        .spans(tag_spans(&edit.text))
        .on_edit_opt(|s: &mut Gallery| match &mut s.dialog {
            Some(Dialog::Notes { text, .. }) => Some(text),
            _ => None,
        })
        .on_submit(|s: &mut Gallery, tx| s.save_notes(tx));
    let editor = scrolled("note-scroll", editor)
        .max_h(360.0)
        .fill(Color::WHITE)
        .border(
            1.0,
            if edit.focused {
                accent()
            } else {
                line_bright()
            },
        );
    let copy = "Write down mods, notes, bio, or add tags.";
    let recognized = format!(
        "{count} tag{} recognized",
        if count == 1 { "" } else { "s" }
    );
    sheet(590.0, 28.0)
        .child(corner_close())
        .child(intro("NOTES", &title(s, character), Some(copy.into())))
        .child(el().h(23.0))
        .child(editor)
        .child(
            row()
                .w_full()
                .mt(12.0)
                .gap(12.0)
                .items_center()
                .justify_between()
                .child(footnote(recognized))
                .child(primary_button_with(
                    "save-note",
                    "Save notes",
                    &CHECK,
                    |s, tx| {
                        s.save_notes(tx);
                    },
                )),
        )
}
