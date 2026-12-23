//! Names, tags and the limits that the archive and the app share.

use std::collections::HashSet;
use std::ops::Range;

use crate::model::Collection;

/// How many portraits one character can have.
pub const MAX_PORTRAITS: usize = 5;

/// The longest name of a collection, and of a character that is created, measured with
/// [`text_length`].
pub const MAX_NAME_LENGTH: usize = 120;

/// The length of a text in UTF-16 units, which is how the archive counts characters.
pub fn text_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The start of a text, at most `max` UTF-16 units long and never with half a character.
pub fn shorten(text: &str, max: usize) -> &str {
    let mut length = 0;
    for (index, character) in text.char_indices() {
        length += character.len_utf16();
        if length > max {
            return &text[..index];
        }
    }
    text
}

/// The game's own files start with a byte order mark, which Rust does not count as white space.
pub(crate) fn is_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `base`, or `base (2)` and so on if a collection already has that name.
pub fn unique_collection_name(collections: &[Collection], base: &str) -> String {
    let taken: HashSet<String> = collections
        .iter()
        .map(|collection| collection.name.to_lowercase())
        .collect();
    let base = shorten(base, MAX_NAME_LENGTH);
    let mut name = base.to_owned();
    let mut number = 2;
    while taken.contains(&name.to_lowercase()) {
        name = numbered_name(base, number);
        number += 1;
    }
    name
}

pub(crate) fn numbered_name(base: &str, number: usize) -> String {
    let suffix = format!(" ({number})");
    format!("{}{suffix}", shorten(base, MAX_NAME_LENGTH - suffix.len()))
}

/// The name of a character that is added without one.
pub fn automatic_character_name(collection: &Collection) -> String {
    const BASE: &str = "Unnamed character";
    let taken: HashSet<String> = collection
        .characters
        .iter()
        .map(|character| trim(&character.name).to_lowercase())
        .collect();
    let mut name = BASE.to_owned();
    let mut number = 2;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{BASE} {number}");
        number += 1;
    }
    name
}

/// Where the `#tags` of a note are, as byte positions that include the `#`.
pub fn note_tag_ranges(note: &str) -> impl Iterator<Item = Range<usize>> {
    let separates = |character: char| is_space(character) || character == ',';
    note.match_indices('#').filter_map(move |(start, _)| {
        if note[..start]
            .chars()
            .next_back()
            .is_some_and(|before| !separates(before))
        {
            return None;
        }
        let tag = &note[start + 1..];
        let length = tag
            .find(|next| separates(next) || next == '#')
            .unwrap_or(tag.len());
        (length > 0).then_some(start..start + 1 + length)
    })
}

/// The `#tags` of a note in lower case, each one once.
pub fn note_tags(note: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    note_tag_ranges(note)
        .map(|range| note[range.start + 1..range.end].to_lowercase())
        .filter(|tag| seen.insert(tag.clone()))
        .collect()
}
