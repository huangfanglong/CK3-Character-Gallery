//! The portrait files in the archive.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf, absolute};

use crate::files::file_error;
use crate::time::now;

const MAX_LOOP_BYTES: usize = 75 * 1024 * 1024;

/// Where a portrait from [`Character::images`](crate::Character::images) is. Relative paths come
/// from versions 1 and 2, which ran in the folder around `data_dir`.
pub fn resolve_image(data_dir: &Path, image: &str) -> PathBuf {
    data_dir.parent().unwrap_or(data_dir).join(image)
}

/// The folder for the portraits of a character. An ID that is no plain name could lead out of
/// the archive.
pub(crate) fn image_directory(data_dir: &Path, character_id: &str) -> Result<PathBuf, String> {
    if !is_plain_id(character_id) {
        return Err("The selected character is invalid.".into());
    }
    Ok(data_dir.join("images").join(character_id))
}

pub(crate) fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Stores a finished portrait file of a character, for example with the extension `png`.
pub fn save_portrait(
    data_dir: &Path,
    character_id: &str,
    bytes: &[u8],
    extension: &str,
) -> Result<PathBuf, String> {
    let write = |file: &mut File| file.write_all(bytes);
    create_portrait(data_dir, character_id, extension, write)
}

/// Stores a copy of a picture file as it is.
pub fn copy_portrait(
    data_dir: &Path,
    character_id: &str,
    source: &Path,
) -> Result<PathBuf, String> {
    let extension = source.extension().filter(|extension| !extension.is_empty());
    let extension = extension.unwrap_or("png".as_ref()).to_string_lossy();
    let extension = extension.to_lowercase();
    let mut picture = File::open(source).map_err(file_error(source))?;
    let copy = |file: &mut File| io::copy(&mut picture, file).map(drop);
    create_portrait(data_dir, character_id, &extension, copy)
}

fn create_portrait(
    data_dir: &Path,
    character_id: &str,
    extension: &str,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<PathBuf, String> {
    let directory = image_directory(data_dir, character_id)?;
    fs::create_dir_all(&directory).map_err(file_error(&directory))?;
    let mut name = now();
    loop {
        let path = directory.join(format!("{name}.{extension}"));
        let mut file = match File::create_new(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                name += 1;
                continue;
            }
            Err(error) => return Err(file_error(&path)(error)),
        };
        if let Err(error) = write(&mut file) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(file_error(&path)(error));
        }
        return Ok(path);
    }
}

/// Stores a recorded loop, which is an MP4 video.
pub fn save_loop(data_dir: &Path, character_id: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("Captured video data is invalid.".into());
    }
    if bytes.len() > MAX_LOOP_BYTES {
        return Err("Captured video exceeds the 75 MiB limit.".into());
    }
    save_portrait(data_dir, character_id, bytes, "mp4")
}

/// Deletes a portrait file, but never one outside the archive. A missing file is no error.
pub fn delete_image(data_dir: &Path, image: &str) -> Result<(), String> {
    let path = resolve_image(data_dir, image);
    let resolve = |path: &Path| absolute(path).map_err(file_error(path));
    if !is_inside(&resolve(&data_dir.join("images"))?, &resolve(&path)?) {
        return Err("Portrait path is outside the local archive.".into());
    }
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(file_error(&path)(error)),
        _ => Ok(()),
    }
}

/// Windows does not distinguish upper and lower case in paths.
fn is_inside(directory: &Path, path: &Path) -> bool {
    let same = |a: Component, b: Component| {
        let lower = |part: Component| part.as_os_str().to_string_lossy().to_lowercase();
        lower(a) == lower(b)
    };
    let mut rest = path.components();
    let shares_start = directory
        .components()
        .all(|part| rest.next().is_some_and(|other| same(part, other)));
    let mut rest = rest.peekable();
    shares_start && rest.peek().is_some() && rest.all(|part| matches!(part, Component::Normal(_)))
}
