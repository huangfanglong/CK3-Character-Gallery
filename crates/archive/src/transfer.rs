//! Exporting, importing and duplicating, always together with the portrait files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::files::{file_error, parse_json, with_suffix};
use crate::model::{Character, Collection, SortMode, new_id};
use crate::portraits::{image_directory, is_plain_id, resolve_image};
use crate::rules::trim;
use crate::time::now;

/// The folder in `parent` that a collection is exported to unless the user chooses another.
pub fn export_folder(parent: &Path, collection_name: &str) -> PathBuf {
    let name: String = collection_name
        .chars()
        .map(|next| {
            if next < ' ' || r#"<>:"/\|?*"#.contains(next) {
                '_'
            } else {
                next
            }
        })
        .collect();
    let name = trim(name.trim_end_matches(['.', ' ']));
    let name = if name.is_empty() { "Collection" } else { name };
    parent.join(if is_device_name(name) {
        format!("_{name}")
    } else {
        name.to_owned()
    })
}

/// Windows reserves these names in every folder.
fn is_device_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let numbered = |start| {
        name.strip_prefix(start)
            .is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
    };
    matches!(name.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

/// Whether a folder holds an exported collection.
pub fn is_export(folder: &Path) -> bool {
    folder.join("characters.json").exists()
}

/// Exports a collection to `folder`. Only an earlier export can be replaced, and it stays until
/// the new one is complete.
pub fn export_collection(
    data_dir: &Path,
    collection: &Collection,
    folder: &Path,
    replace: bool,
) -> Result<(), String> {
    if folder.exists() {
        if !replace {
            return Err("The export folder already exists.".into());
        }
        if !is_export(folder) {
            return Err(
                "The existing folder is not a collection export and will not be replaced.".into(),
            );
        }
    }
    let staging = with_suffix(folder, &format!(".tmp-{}", new_id()));
    let result = write_export(data_dir, collection, &staging)
        .and_then(|()| move_into_place(&staging, folder));
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn write_export(data_dir: &Path, collection: &Collection, folder: &Path) -> Result<(), String> {
    let images = folder.join("images");
    fs::create_dir_all(&images).map_err(file_error(&images))?;
    let mut characters = Vec::new();
    for character in &collection.characters {
        let id = if is_plain_id(&character.id) {
            character.id.clone()
        } else {
            new_id()
        };
        let files = copy_portraits(
            character
                .images
                .iter()
                .map(|image| resolve_image(data_dir, image)),
            &images.join(&id),
            "export",
            &character.name,
        )?;
        let file_name = |path: &PathBuf| path.file_name().unwrap_or_default().display().to_string();
        let images = files.iter().map(file_name).collect();
        characters.push(
            Character {
                id,
                images,
                cover_index: character.cover(),
                ..character.clone()
            }
            .to_json(),
        );
    }
    let information = json!({
        "formatVersion": 3,
        "name": collection.name,
        "sortMode": collection.sort_mode.unwrap_or_default().name(),
    });
    for (name, content) in [
        ("characters.json", Value::Array(characters)),
        ("gallery.json", information),
    ] {
        let path = folder.join(name);
        fs::write(&path, format!("{content:#}")).map_err(file_error(&path))?;
    }
    Ok(())
}

fn move_into_place(staging: &Path, folder: &Path) -> Result<(), String> {
    if !folder.exists() {
        return fs::rename(staging, folder).map_err(file_error(folder));
    }
    let previous = with_suffix(folder, &format!(".previous-{}", new_id()));
    fs::rename(folder, &previous).map_err(file_error(folder))?;
    if let Err(error) = fs::rename(staging, folder) {
        let _ = fs::rename(&previous, folder);
        return Err(file_error(folder)(error));
    }
    fs::remove_dir_all(&previous).map_err(file_error(&previous))
}

/// Copies portraits into `directory`, where their position becomes their name.
fn copy_portraits(
    sources: impl Iterator<Item = PathBuf>,
    directory: &Path,
    purpose: &str,
    character_name: &str,
) -> Result<Vec<PathBuf>, String> {
    let mut copies = Vec::new();
    for (index, source) in sources.enumerate() {
        let extension = source.extension().filter(|extension| !extension.is_empty());
        let extension = extension.unwrap_or("png".as_ref()).display();
        let copy = directory.join(format!("{index}.{extension}"));
        fs::create_dir_all(directory)
            .and_then(|()| fs::copy(&source, &copy))
            .map_err(|error| {
                let name = source.file_name().unwrap_or_default().display();
                format!("Could not {purpose} portrait \"{name}\" for {character_name}: {error}")
            })?;
        copies.push(copy);
    }
    Ok(copies)
}

/// What an exported collection says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportInfo {
    /// The folder of the export, even if the one around it was chosen.
    pub folder: PathBuf,
    /// The name to suggest for the imported collection.
    pub name: String,
    pub sort_mode: SortMode,
}

/// Finds the exported collection in a folder that the user chose.
pub fn read_export(folder: &Path) -> Result<ExportInfo, String> {
    let folder = find_export(folder)?;
    let information = fs::read(folder.join("gallery.json"))
        .ok()
        .and_then(|bytes| parse_json(&bytes))
        .unwrap_or_default();
    let name = information["name"]
        .as_str()
        .map(trim)
        .filter(|name| !name.is_empty());
    let folder_name = folder.file_name().unwrap_or_default().display().to_string();
    Ok(ExportInfo {
        name: name.map_or(folder_name, str::to_owned),
        sort_mode: SortMode::from_json(&information["sortMode"]).unwrap_or_default(),
        folder,
    })
}

fn find_export(folder: &Path) -> Result<PathBuf, String> {
    if is_export(folder) {
        return Ok(folder.to_owned());
    }
    let subfolders = |entry: io::Result<fs::DirEntry>| {
        let entry = entry.ok()?;
        entry.file_type().ok()?.is_dir().then(|| entry.path())
    };
    let mut exports = fs::read_dir(folder)
        .map_err(file_error(folder))?
        .filter_map(subfolders)
        .filter(|folder| is_export(folder));
    match (exports.next(), exports.next()) {
        (Some(export), None) => Ok(export),
        (Some(_), Some(_)) => Err("This folder contains multiple collection exports. Select the collection folder you want to import.".into()),
        (None, _) => Err("No characters.json was found in this folder or its immediate subfolders.".into()),
    }
}

/// Copies an exported collection into the archive under a new name. The caller adds the result
/// to the archive and saves it.
pub fn import_collection(data_dir: &Path, folder: &Path, name: &str) -> Result<Collection, String> {
    let ExportInfo {
        folder, sort_mode, ..
    } = read_export(folder)?;
    let file = folder.join("characters.json");
    let source = fs::read(&file).map_err(file_error(&file))?;
    let Some(Value::Array(entries)) = parse_json(&source) else {
        return Err("characters.json must contain a character list.".into());
    };

    let records = entries.into_iter().filter_map(|entry| match entry {
        Value::Object(fields) if fields.get("name").is_some_and(Value::is_string) => Some(fields),
        _ => None,
    });
    let characters = copy_characters(data_dir, records, |fields| {
        import_character(data_dir, &folder, fields)
    })?;
    Ok(Collection {
        characters,
        sort_mode: Some(sort_mode),
        ..Collection::new(name)
    })
}

fn import_character(
    data_dir: &Path,
    folder: &Path,
    mut fields: Map<String, Value>,
) -> Result<Character, String> {
    // Version 4 leaves out what is no text here. A number would look like DNA that is ready.
    for key in ["title", "note", "dna"] {
        if !fields.get(key).is_some_and(Value::is_string) {
            fields.shift_remove(key);
        }
    }
    let has_list = fields.get("images").is_some_and(Value::is_array);
    let (source, _) = Character::from_fields(fields);
    let images = folder.join("images");
    let portraits = if !is_plain_id(&source.id) {
        // Such an ID could lead to files outside of the export.
        Vec::new()
    } else if has_list {
        let file_name =
            |image: &String| Path::new(image).file_name().unwrap_or_default().to_owned();
        source
            .images
            .iter()
            .map(|image| images.join(&source.id).join(file_name(image)))
            .collect()
    } else if source.extra.get("image").is_some_and(Value::is_string) {
        // Exports of version 1 have one portrait per character.
        vec![images.join(format!("{}.png", source.id))]
    } else {
        Vec::new()
    };
    let mut character = with_new_portraits(data_dir, &source, portraits, "import")?;
    character.created = source.created.or_else(|| Some(now()));
    character.modified = source.modified.or_else(|| Some(now()));
    // An export can come from anywhere, so only what the gallery knows is taken over.
    character
        .extra
        .retain(|key, value| key == "color" && value.is_string());
    Ok(character)
}

/// Copies a character with its portraits, so that neither record depends on the other.
pub fn duplicate_character(
    data_dir: &Path,
    character: &Character,
    name: &str,
) -> Result<Character, String> {
    let now = Some(now());
    let copy = copy_character(data_dir, character)?;
    Ok(Character {
        name: name.to_owned(),
        created: now,
        modified: now,
        ..copy
    })
}

/// Copies a collection with everything in it.
pub fn duplicate_collection(
    data_dir: &Path,
    collection: &Collection,
    name: &str,
) -> Result<Collection, String> {
    let characters = copy_characters(data_dir, collection.characters.iter(), |character| {
        copy_character(data_dir, character)
    })?;
    Ok(Collection {
        name: name.to_owned(),
        characters,
        sort_mode: collection.sort_mode,
        modified: Some(now()),
        extra: collection.extra.clone(),
    })
}

fn copy_character(data_dir: &Path, character: &Character) -> Result<Character, String> {
    let portraits = character
        .images
        .iter()
        .map(|image| resolve_image(data_dir, image))
        .collect();
    with_new_portraits(data_dir, character, portraits, "duplicate")
}

/// Copies all characters or none.
fn copy_characters<T>(
    data_dir: &Path,
    sources: impl Iterator<Item = T>,
    copy: impl Fn(T) -> Result<Character, String>,
) -> Result<Vec<Character>, String> {
    let mut copies: Vec<Character> = Vec::new();
    for source in sources {
        match copy(source) {
            Ok(character) => copies.push(character),
            Err(error) => {
                for character in &copies {
                    remove_portraits(data_dir, &character.id);
                }
                return Err(error);
            }
        }
    }
    Ok(copies)
}

/// The same record with an ID of its own and copies of the given portrait files.
fn with_new_portraits(
    data_dir: &Path,
    source: &Character,
    portraits: Vec<PathBuf>,
    purpose: &str,
) -> Result<Character, String> {
    let id = new_id();
    let directory = image_directory(data_dir, &id)?;
    let images = copy_portraits(portraits.into_iter(), &directory, purpose, &source.name)
        .inspect_err(|_| remove_portraits(data_dir, &id))?;
    let images: Vec<String> = images
        .iter()
        .map(|image| image.display().to_string())
        .collect();
    let cover_index = source.cover().min(images.len().saturating_sub(1));
    Ok(Character {
        id,
        images,
        cover_index,
        ..source.clone()
    })
}

fn remove_portraits(data_dir: &Path, character_id: &str) {
    if let Ok(directory) = image_directory(data_dir, character_id) {
        let _ = fs::remove_dir_all(directory);
    }
}
