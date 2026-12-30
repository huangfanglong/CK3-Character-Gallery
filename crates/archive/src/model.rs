//! Collections and characters, and how the archive stores them as JSON.

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::rules::{MAX_NAME_LENGTH, note_tags, shorten, trim};
use crate::time::{now, read_time};

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortMode {
    /// Last modified first.
    #[default]
    Recent,
    /// The order that the user made.
    Custom,
    Name,
    /// First created first.
    Oldest,
}

impl SortMode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Custom => "custom",
            Self::Name => "name",
            Self::Oldest => "oldest",
        }
    }

    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        [Self::Recent, Self::Custom, Self::Name, Self::Oldest]
            .into_iter()
            .find(|mode| value == mode.name())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collection {
    pub name: String,
    pub characters: Vec<Character>,
    pub sort_mode: Option<SortMode>,
    /// Milliseconds since 1970.
    pub modified: Option<i64>,
    /// What else the file says about the collection: unknown fields and unusable values.
    pub extra: Map<String, Value>,
}

impl Collection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// The collection without its characters, and the entries for them. `None` if the value is
    /// no collection.
    pub(crate) fn from_json(value: Value) -> Option<(Self, Vec<Value>)> {
        let Value::Object(mut fields) = value else {
            return None;
        };
        let name = fields
            .get("name")?
            .as_str()
            .filter(|name| !trim(name).is_empty())?
            .to_owned();
        fields.shift_remove("name");
        let Value::Array(characters) = fields.shift_remove("characters")? else {
            return None;
        };
        let collection = Self {
            name,
            characters: Vec::new(),
            sort_mode: take(&mut fields, "sortMode", SortMode::from_json),
            modified: take(&mut fields, "modified", read_time),
            extra: fields,
        };
        Some((collection, characters))
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut fields = Map::new();
        fields.insert("name".into(), self.name.as_str().into());
        if let Some(sort_mode) = self.sort_mode {
            fields.insert("sortMode".into(), sort_mode.name().into());
        }
        if let Some(modified) = self.modified {
            fields.insert("modified".into(), modified.into());
        }
        add_missing(&mut fields, &self.extra);
        let characters = self.characters.iter().map(Character::to_json).collect();
        fields.insert("characters".into(), Value::Array(characters));
        Value::Object(fields)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Character {
    pub id: String,
    pub name: String,
    pub title: String,
    pub note: String,
    pub dna: String,
    pub tags: Vec<String>,
    /// The portrait files. [`resolve_image`](crate::resolve_image) says where they are.
    pub images: Vec<String>,
    pub cover_index: usize,
    /// Milliseconds since 1970.
    pub created: Option<i64>,
    /// Milliseconds since 1970.
    pub modified: Option<i64>,
    pub name_color: Option<[u8; 3]>,
    pub title_color: Option<[u8; 3]>,
    pub title_glow_color: Option<[u8; 3]>,
    /// What else the file says about the character: unknown fields and unusable values.
    pub extra: Map<String, Value>,
}

impl Character {
    /// A record that is created now, with an ID of its own.
    pub fn new(name: &str, dna: &str) -> Self {
        let now = now();
        Self {
            id: new_id(),
            name: shorten(trim(name), MAX_NAME_LENGTH).to_owned(),
            dna: trim(dna).to_owned(),
            created: Some(now),
            modified: Some(now),
            ..Self::default()
        }
    }

    /// The position of the cover in `images`, even if `cover_index` is not one.
    pub fn cover(&self) -> usize {
        self.cover_index.min(self.images.len().saturating_sub(1))
    }

    pub fn is_draft(&self) -> bool {
        trim(&self.dna).is_empty()
    }

    /// `None` if the value is no record. Otherwise the flag says whether it had damaged values,
    /// which are left out.
    pub(crate) fn from_json(value: Value) -> Option<(Self, bool)> {
        let Value::Object(fields) = value else {
            return None;
        };
        let has_id = fields.get("id")?.as_str().is_some_and(|id| !id.is_empty());
        let has_name = fields.get("name")?.is_string();
        let has_dna = fields
            .get("dna")
            .is_none_or(|dna| dna.is_string() || dna.is_null());
        (has_id && has_name && has_dna).then(|| Self::from_fields(fields))
    }

    /// Reads whatever is usable. The archive and an exported collection are both files that
    /// other programs can change, and one bad value must not cost the whole record.
    pub(crate) fn from_fields(mut fields: Map<String, Value>) -> (Self, bool) {
        let mut damaged = false;
        fields.retain(|key, value| {
            let usable = match key.as_str() {
                "title" | "note" | "created" | "modified" | "coverIndex" => {
                    !value.is_object() && !value.is_array()
                }
                "tags" | "images" => value.is_array() || value.is_null(),
                // These follow from the other fields.
                "status" | "variants" => return false,
                _ => return !key.starts_with('_'),
            };
            damaged |= !usable;
            usable
        });

        let note = take(&mut fields, "note", read_text).unwrap_or_default();
        let listed_tags = take(&mut fields, "tags", read_list).unwrap_or_default();
        let mut tags: Vec<String> = listed_tags.iter().filter_map(read_text).collect();
        damaged |= tags.len() < listed_tags.len();
        let tags_in_note = note_tags(&note);
        if !tags_in_note.is_empty() {
            tags = tags_in_note;
        }

        let is_portrait = |image: &&Value| image.as_str().is_some_and(|image| !image.is_empty());
        let listed_images = take(&mut fields, "images", read_list).unwrap_or_default();
        let images: Vec<String> = listed_images
            .iter()
            .filter(is_portrait)
            .filter_map(read_text)
            .collect();
        damaged |= images.len() < listed_images.len();
        // The cover is a position in this list, so it moves up together with its portrait.
        let cover = take(&mut fields, "coverIndex", read_position).unwrap_or_default();
        let cover = listed_images.iter().take(cover).filter(is_portrait).count();

        let title = take(&mut fields, "title", read_text).unwrap_or_default();
        let mut character = Self {
            id: take(&mut fields, "id", read_text).unwrap_or_default(),
            name: take(&mut fields, "name", read_text).unwrap_or_default(),
            title: if title == "Uncatalogued character" {
                String::new()
            } else {
                title
            },
            note,
            dna: take(&mut fields, "dna", read_text).unwrap_or_default(),
            tags,
            images,
            cover_index: cover,
            created: take(&mut fields, "created", read_time),
            modified: take(&mut fields, "modified", read_time),
            name_color: take(&mut fields, "nameColor", read_color),
            title_color: take(&mut fields, "titleColor", read_color),
            title_glow_color: take(&mut fields, "titleGlowColor", read_color),
            extra: fields,
        };
        character.cover_index = character.cover();
        (character, damaged)
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut fields = Map::new();
        fields.insert("id".into(), self.id.as_str().into());
        fields.insert("name".into(), self.name.as_str().into());
        for (key, text) in [("title", &self.title), ("note", &self.note)] {
            if !text.is_empty() {
                fields.insert(key.into(), text.as_str().into());
            }
        }
        fields.insert("images".into(), self.images.clone().into());
        if self.cover_index > 0 {
            fields.insert("coverIndex".into(), self.cover_index.into());
        }
        fields.insert("dna".into(), self.dna.as_str().into());
        fields.insert("tags".into(), self.tags.clone().into());
        for (key, time) in [("created", self.created), ("modified", self.modified)] {
            if let Some(time) = time {
                fields.insert(key.into(), time.into());
            }
        }
        for (key, color) in [
            ("nameColor", self.name_color),
            ("titleColor", self.title_color),
            ("titleGlowColor", self.title_glow_color),
        ] {
            if let Some([red, green, blue]) = color {
                fields.insert(
                    key.into(),
                    format!("#{red:02x}{green:02x}{blue:02x}").into(),
                );
            }
        }
        add_missing(&mut fields, &self.extra);
        Value::Object(fields)
    }
}

/// Takes a field out of a record. A value that cannot be converted stays there, so that it is
/// kept as it is.
fn take<T>(
    fields: &mut Map<String, Value>,
    key: &str,
    convert: impl FnOnce(&Value) -> Option<T>,
) -> Option<T> {
    let value = fields.get(key)?;
    let converted = convert(value);
    if converted.is_some() || value.is_null() {
        fields.shift_remove(key);
    }
    converted
}

fn add_missing(fields: &mut Map<String, Value>, extra: &Map<String, Value>) {
    for (key, value) in extra {
        fields.entry(key.as_str()).or_insert_with(|| value.clone());
    }
}

fn read_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    }
}

fn read_list(value: &Value) -> Option<Vec<Value>> {
    value.as_array().cloned()
}

fn read_position(value: &Value) -> Option<usize> {
    let number = value
        .as_f64()
        .or_else(|| trim(value.as_str()?).parse().ok())?;
    (number >= 0.0).then_some(number as usize)
}

fn read_color(value: &Value) -> Option<[u8; 3]> {
    parse_color(value.as_str()?)
}

/// Reads a color like `#df966d`.
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some([red, green, blue])
}
