//! Reading and replacing files safely.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The message for a file or folder that the system refuses to read or write.
pub(crate) fn file_error(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// The content of a file, or `None` if there is no such file.
pub(crate) fn read_existing(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// One odd character or number does not make a file unreadable. `None` means that it is no JSON.
pub(crate) fn parse_json(bytes: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_slice(&replace_oddities(text)))
        .ok()
}

/// Replaces what earlier versions could read and Rust cannot.
///
/// They could cut an emoji in half when they shortened a name. JSON can store such a half as
/// `\ud83d`, but it is no text. A number like `1e400` is too large to calculate with, and they
/// saved it as `null`.
fn replace_oddities(json: &str) -> Vec<u8> {
    fn escaped_unit(json: &[u8], index: usize) -> Option<u32> {
        let digits = json.get(index..index + 6)?.strip_prefix(b"\\u")?;
        u32::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()
    }

    let mut json = json.as_bytes().to_vec();
    let mut index = 0;
    let mut in_text = false;
    while index < json.len() {
        match json[index] {
            b'\\' => match escaped_unit(&json, index) {
                Some(0xd800..=0xdbff)
                    if matches!(escaped_unit(&json, index + 6), Some(0xdc00..=0xdfff)) =>
                {
                    index += 12;
                }
                Some(0xd800..=0xdfff) => {
                    json[index + 2..index + 6].copy_from_slice(b"fffd");
                    index += 6;
                }
                _ => index += 2,
            },
            b'-' | b'0'..=b'9' if !in_text => {
                let in_number =
                    |byte: &u8| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E');
                let length = json[index..]
                    .iter()
                    .take_while(|byte| in_number(byte))
                    .count();
                let number = &mut json[index..index + length];
                let value = str::from_utf8(number)
                    .ok()
                    .and_then(|number| number.parse().ok());
                if value.is_some_and(f64::is_infinite) {
                    // The shortest of these numbers, like 9e308, are longer than the new value.
                    number.fill(b' ');
                    number[..4].copy_from_slice(b"null");
                }
                index += length;
            }
            byte => {
                in_text ^= byte == b'"';
                index += 1;
            }
        }
    }
    json
}

/// The complete new version of a file. It lies next to the old one until `commit` puts it in
/// place, and disappears if that never happens.
pub(crate) struct Replacement {
    temporary: PathBuf,
    target: PathBuf,
}

impl Replacement {
    pub(crate) fn write(target: &Path, content: &Value) -> io::Result<Self> {
        let replacement = Self {
            temporary: with_suffix(target, ".tmp"),
            target: target.to_owned(),
        };
        let mut file = File::create(&replacement.temporary)?;
        file.write_all(&serde_json::to_vec_pretty(content)?)?;
        // Otherwise a power failure can leave an empty file in place of the old one.
        file.sync_all()?;
        Ok(replacement)
    }

    pub(crate) fn commit(self) -> io::Result<()> {
        fs::rename(&self.temporary, &self.target)
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temporary);
    }
}

/// Copies a file. The copy is complete on the disk after this, so the original may go.
pub(crate) fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    File::options().write(true).open(to)?.sync_all()
}

/// The same path with something added to the last name in it.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    path.with_file_name(name)
}
