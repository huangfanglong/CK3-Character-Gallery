//! Opening, repairing and saving the archive file.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{Replacement, copy_file, file_error, parse_json, read_existing};
use crate::model::{Character, Collection, new_id};
use crate::rules::{MAX_NAME_LENGTH, numbered_name, shorten, text_length, trim};
use crate::time::now;

const ARCHIVE_NAME: &str = "galleries.json";

/// The archive as [`open`] found it.
#[derive(Clone, Debug)]
pub struct Opened {
    pub collections: Vec<Collection>,
    /// What had to be left out or changed, as a message for the user.
    pub warning: Option<String>,
    /// The untouched original of a damaged archive. [`save`] removes it as soon as something
    /// is deleted from the archive.
    pub recovery_file: Option<PathBuf>,
}

/// What became of the recovery copies in a save.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub copies_removed: usize,
    /// Why another one is still there, as a message for the user.
    pub problem: Option<String>,
}

/// Opens the archive in `data_dir`, or creates it. Damaged entries are left out after the
/// original file was copied. After an error, nothing may be saved until this works, because
/// that would replace an archive that nobody has seen.
pub fn open(data_dir: &Path) -> Result<Opened, String> {
    open_at(data_dir, now())
}

fn open_at(data_dir: &Path, now: i64) -> Result<Opened, String> {
    let file = prepare(data_dir)?;
    let Some(source) = read_existing(&file).map_err(file_error(&file))? else {
        let collections = default_collections();
        write_archive(&file, &collections).map_err(file_error(&file))?;
        return Ok(Opened {
            collections,
            warning: None,
            recovery_file: None,
        });
    };

    let recovery_name = format!("{ARCHIVE_NAME}.corrupt-{now}");
    let recovery_file = data_dir.join(&recovery_name);
    let usable = read_archive(&source)
        .filter(|contents| !contents.collections.is_empty() || contents.lost == 0);
    let Some(mut contents) = usable else {
        let collections = default_collections();
        replace_damaged(&file, &recovery_file, &collections)?;
        let warning =
            format!("The archive was unreadable. A recovery copy was saved as {recovery_name}.");
        return Ok(Opened {
            collections,
            warning: Some(warning),
            recovery_file: Some(recovery_file),
        });
    };
    if contents.collections.is_empty() {
        // Nothing is lost in an empty list, but the first character needs a collection.
        contents.collections = default_collections();
    }

    let mut collections = contents.collections;
    let separated = separate_records(&mut collections);
    let (shortened, renamed) = repair_names(&mut collections);
    let damage = describe_damage(contents.lost, contents.incomplete);
    let damaged = damage.is_some();
    if damaged {
        replace_damaged(&file, &recovery_file, &collections)?;
    } else if separated || renamed.is_some() {
        // Favorites and the dock remember IDs and names, so they must stay the same from now
        // on. Nothing is left out here, so a file that cannot be written now is no problem.
        let _ = write_archive(&file, &collections);
    }

    let mut warnings = Vec::new();
    if let Some(damage) = damage {
        warnings.push(damage);
        warnings.push(format!(
            "A recovery copy of the original archive was saved as {recovery_name}."
        ));
    }
    if shortened {
        warnings.push(format!(
            "Collection names longer than {MAX_NAME_LENGTH} characters were shortened on load."
        ));
    }
    if let Some(name) = renamed {
        warnings.push(format!(
            "Some collections had the same name and were renamed, for example to \"{name}\"."
        ));
    }
    Ok(Opened {
        collections,
        warning: (!warnings.is_empty()).then(|| warnings.join(" ")),
        recovery_file: damaged.then_some(recovery_file),
    })
}

fn describe_damage(lost: usize, incomplete: usize) -> Option<String> {
    let lost = match lost {
        0 => None,
        1 => Some("1 damaged entry could not be loaded.".to_owned()),
        _ => Some(format!("{lost} damaged entries could not be loaded.")),
    };
    let incomplete = match incomplete {
        0 => None,
        1 => Some("1 character was loaded without its damaged values.".to_owned()),
        _ => Some(format!(
            "{incomplete} characters were loaded without their damaged values."
        )),
    };
    let sentences: Vec<String> = lost.into_iter().chain(incomplete).collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// Replaces the archive. If a record or a collection name disappears with that, the recovery
/// copies go as well, because they would keep what the user deleted.
pub fn save(data_dir: &Path, collections: &[Collection]) -> Result<Saved, String> {
    let valid = collections.iter().all(|collection| {
        !trim(&collection.name).is_empty()
            && collection
                .characters
                .iter()
                .all(|character| !character.id.is_empty())
    });
    if !valid {
        return Err("The archive must contain valid collections and character records.".into());
    }

    let file = prepare(data_dir)?;
    let previous = read_existing(&file).map_err(file_error(&file))?;
    let previous = previous.and_then(|source| read_archive(&source));
    write_archive(&file, collections).map_err(file_error(&file))?;
    // Nobody knows what an unreadable archive contained, so its copies go as well.
    let removes_content = previous.is_none_or(|previous| {
        previous.lost > 0 || removes_content(&previous.collections, collections)
    });
    // Not before the new archive is in place: if that fails, the copies are still needed.
    Ok(if removes_content {
        remove_recovery_copies(data_dir)
    } else {
        Saved::default()
    })
}

/// Creates the folders of the archive and returns the path of its file.
fn prepare(data_dir: &Path) -> Result<PathBuf, String> {
    let images = data_dir.join("images");
    fs::create_dir_all(&images).map_err(file_error(&images))?;
    Ok(data_dir.join(ARCHIVE_NAME))
}

fn default_collections() -> Vec<Collection> {
    vec![Collection::new("Default")]
}

fn archive_json(collections: &[Collection]) -> Value {
    Value::Array(collections.iter().map(Collection::to_json).collect())
}

fn write_archive(file: &Path, collections: &[Collection]) -> io::Result<()> {
    Replacement::write(file, &archive_json(collections))?.commit()
}

/// Replaces an archive of which something had to be left out. The original is copied first, so
/// that nothing of it is lost and there is an archive at every moment.
fn replace_damaged(
    file: &Path,
    recovery_file: &Path,
    collections: &[Collection],
) -> Result<(), String> {
    let result = copy_file(file, recovery_file)
        .map_err(file_error(recovery_file))
        .and_then(|()| write_archive(file, collections).map_err(file_error(file)));
    if result.is_err() {
        // The original is still in its place. The next attempt makes a copy of its own.
        let _ = fs::remove_file(recovery_file);
    }
    result
}

/// What is usable in an archive file.
#[derive(Default)]
struct Contents {
    collections: Vec<Collection>,
    /// Entries that are no collection or no character.
    lost: usize,
    /// Characters that were read without their damaged values.
    incomplete: usize,
}

/// One malformed entry must not hide every other character. `None` if this is no archive.
fn read_archive(source: &[u8]) -> Option<Contents> {
    let Value::Array(entries) = parse_json(source)? else {
        return None;
    };
    let mut contents = Contents::default();
    for entry in entries {
        let Some((mut collection, entries)) = Collection::from_json(entry) else {
            contents.lost += 1;
            continue;
        };
        for entry in entries {
            match Character::from_json(entry) {
                Some((character, damaged)) => {
                    collection.characters.push(character);
                    contents.incomplete += usize::from(damaged);
                }
                None => contents.lost += 1,
            }
        }
        contents.collections.push(collection);
    }
    Some(contents)
}

/// The app finds a record by its ID, so two sharing one would be edited and deleted together.
fn separate_records(collections: &mut [Collection]) -> bool {
    let mut used = HashSet::new();
    let mut separated = false;
    for character in collections
        .iter_mut()
        .flat_map(|collection| &mut collection.characters)
    {
        if !used.insert(character.id.clone()) {
            character.id = new_id();
            separated = true;
        }
    }
    separated
}

/// The app finds a collection by its name, and no name may be too long. Says whether a name was
/// shortened, and gives an example if one had to be changed because it was used twice.
fn repair_names(collections: &mut [Collection]) -> (bool, Option<String>) {
    let mut taken: HashSet<String> = collections
        .iter()
        .map(|collection| shorten(&collection.name, MAX_NAME_LENGTH).to_lowercase())
        .collect();
    let mut used = HashSet::new();
    let mut shortened = false;
    let mut renamed = None;
    for collection in collections {
        let base = shorten(&collection.name, MAX_NAME_LENGTH);
        let mut name = base.to_owned();
        let mut number = 2;
        // A new name must not be one that a later collection already has.
        while used.contains(&name) || (name != base && taken.contains(&name.to_lowercase())) {
            name = numbered_name(base, number);
            number += 1;
        }
        used.insert(name.clone());
        taken.insert(name.to_lowercase());
        if text_length(&collection.name) > MAX_NAME_LENGTH {
            shortened = true;
        } else if name != collection.name && renamed.is_none() {
            renamed = Some(name.clone());
        }
        collection.name = name;
    }
    (shortened, renamed)
}

fn removes_content(previous: &[Collection], next: &[Collection]) -> bool {
    fn count<'a>(values: impl Iterator<Item = &'a String>) -> HashMap<&'a str, usize> {
        let mut counts = HashMap::new();
        for value in values {
            *counts.entry(value.as_str()).or_default() += 1;
        }
        counts
    }
    fn names(collections: &[Collection]) -> impl Iterator<Item = &String> {
        collections.iter().map(|collection| &collection.name)
    }
    fn ids(collections: &[Collection]) -> impl Iterator<Item = &String> {
        collections
            .iter()
            .flat_map(|collection| &collection.characters)
            .map(|record| &record.id)
    }

    let fewer = |before: HashMap<&str, usize>, after: HashMap<&str, usize>| {
        before
            .iter()
            .any(|(value, count)| after.get(value).is_none_or(|left| left < count))
    };
    fewer(count(names(previous)), count(names(next)))
        || fewer(count(ids(previous)), count(ids(next)))
}

/// Another program can hold a copy. The archive is saved by then, so that is only reported.
fn remove_recovery_copies(data_dir: &Path) -> Saved {
    let prefix = format!("{ARCHIVE_NAME}.corrupt-");
    let mut saved = Saved::default();
    for entry in fs::read_dir(data_dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix(&prefix));
        let is_copy = number.is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        });
        if !is_copy || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => saved.copies_removed += 1,
            Err(error) => {
                let error = file_error(&entry.path())(error);
                saved.problem = Some(format!(
                    "Your change is saved, but a recovery copy still contains what you removed. Delete it yourself: {error}"
                ));
            }
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_entries_are_never_dropped_without_a_recovery_copy() {
        let folder = std::env::temp_dir().join(format!("ck3-archive-test-{}", new_id()));
        let damaged = r#"[{ "name": "Court", "characters": [null] }]"#;
        // A folder in place of the copy makes copying fail.
        fs::create_dir_all(folder.join("galleries.json.corrupt-123")).unwrap();
        fs::write(folder.join("galleries.json"), damaged).unwrap();
        let result = open_at(&folder, 123);
        let archive = fs::read_to_string(folder.join("galleries.json")).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(result.is_err());
        assert_eq!(archive, damaged);
    }
}
