//! Reads what version 4 kept in the `localStorage` of its Chromium profile.
//!
//! Chromium stores that in a LevelDB: `.ldb` files with sorted tables, and a `.log` with the
//! latest changes. An entry with a higher sequence number is newer, and older ones stay in the
//! files for a while. The files are only read, never locked or changed.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;

/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
const IN_USE: [i32; 2] = [32, 33];

/// Everything that pages from `file://` stored. What is damaged or missing is left out. An error
/// means that another program uses one of the files at the moment, so that it pays to wait.
pub(crate) fn read_local_storage(profile: &Path) -> io::Result<HashMap<String, String>> {
    let mut entries = Entries::default();
    let files = fs::read_dir(profile.join("Local Storage").join("leveldb"));
    for file in files.into_iter().flatten().flatten() {
        let path = file.path();
        let kind = path.extension().and_then(OsStr::to_str);
        if !matches!(kind, Some("log" | "ldb")) {
            continue;
        }
        match fs::read(&path) {
            Ok(log) if kind == Some("log") => read_log(&log, &mut entries),
            Ok(table) => read_table(&table, &mut entries).unwrap_or_default(),
            Err(error) if error.raw_os_error().is_some_and(|e| IN_USE.contains(&e)) => {
                return Err(error);
            }
            Err(_) => {}
        }
    }
    Ok(entries.into_values())
}

/// The newest entry for every key. Without a value, the key was deleted.
#[derive(Default)]
struct Entries(HashMap<Vec<u8>, (u64, Option<Vec<u8>>)>);

impl Entries {
    fn add(&mut self, sequence: u64, key: &[u8], value: Option<&[u8]>) {
        if self.0.get(key).is_none_or(|(known, _)| *known <= sequence) {
            self.0
                .insert(key.to_owned(), (sequence, value.map(<[u8]>::to_owned)));
        }
    }

    fn into_values(self) -> HashMap<String, String> {
        let decode_entry = |(key, (_, value)): (Vec<u8>, (u64, Option<Vec<u8>>))| {
            Some((decode(key.strip_prefix(b"_file://\0")?)?, decode(&value?)?))
        };
        self.0.into_iter().filter_map(decode_entry).collect()
    }
}

/// The first byte of a text says whether it is UTF-16 or Latin-1.
fn decode(text: &[u8]) -> Option<String> {
    match text.split_first()? {
        (0, text) => {
            let units = text
                .as_chunks()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit));
            Some(String::from_utf16_lossy(&units.collect::<Vec<u16>>()))
        }
        (1, text) => Some(text.iter().copied().map(char::from).collect()),
        _ => None,
    }
}

/// A log is divided into blocks. A record that does not fit into the rest of one continues in
/// the next.
fn read_log(log: &[u8], entries: &mut Entries) {
    let mut record = Vec::new();
    for block in log.chunks(32 * 1024) {
        let mut block = Reader(block);
        while let Some((kind, part)) = read_part(&mut block) {
            // 1 is a whole record, while 2, 3 and 4 are the start, middle and end of one.
            if matches!(kind, 1 | 2) {
                record.clear();
            }
            record.extend_from_slice(part);
            if matches!(kind, 1 | 4) {
                read_batch(&record, entries);
            }
        }
    }
}

fn read_part<'a>(block: &mut Reader<'a>) -> Option<(u8, &'a [u8])> {
    let _checksum = block.take(4)?;
    let length = block.number(2)?;
    let kind = block.byte().filter(|kind| (1..=4).contains(kind))?;
    Some((kind, block.take(length)?))
}

/// Changes that were made together. Their sequence numbers follow one another.
fn read_batch(batch: &[u8], entries: &mut Entries) -> Option<()> {
    let mut batch = Reader(batch);
    let first = batch.number(8)? as u64;
    let count = batch.number(4)? as u64;
    for sequence in first..first.checked_add(count)? {
        let is_value = batch.byte()? == 1;
        let key = batch.sized()?;
        let value = if is_value { Some(batch.sized()?) } else { None };
        entries.add(sequence, key, value);
    }
    Some(())
}

/// The end of a table points to an index, which points to the blocks with the entries.
fn read_table(table: &[u8], entries: &mut Entries) -> Option<()> {
    let mut footer = Reader(table.last_chunk::<48>()?);
    let _position_of_statistics = (footer.varint()?, footer.varint()?);
    let index = read_block(table, &mut footer)?;
    for (_, position) in block_entries(&index)? {
        let Some(block) = read_block(table, &mut Reader(&position)) else {
            continue;
        };
        for (key, value) in block_entries(&block)? {
            // The last eight bytes of a key are its kind and its sequence number.
            let (key, number) = key.split_last_chunk::<8>()?;
            let number = u64::from_le_bytes(*number);
            entries.add(number >> 8, key, (number & 0xff == 1).then_some(&value));
        }
    }
    Some(())
}

fn read_block(table: &[u8], position: &mut Reader) -> Option<Vec<u8>> {
    let start = position.varint()?;
    let end = start.checked_add(position.varint()?)?;
    let block = table.get(start..end)?;
    match table.get(end)? {
        0 => Some(block.to_owned()),
        1 => decompress(block),
        _ => None,
    }
}

/// A key leaves out what it shares with the start of the one before.
fn block_entries(block: &[u8]) -> Option<Vec<(Vec<u8>, Vec<u8>)>> {
    let (block, restarts) = block.split_last_chunk::<4>()?;
    let restarts = u32::from_le_bytes(*restarts) as usize * 4;
    let mut block = Reader(block.get(..block.len().checked_sub(restarts)?)?);
    let mut entries: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    while !block.0.is_empty() {
        let (shared, rest, length) = (block.varint()?, block.varint()?, block.varint()?);
        let before = entries.last().map_or(&[][..], |(key, _)| key);
        let key = [before.get(..shared)?, block.take(rest)?].concat();
        entries.push((key, block.take(length)?.to_owned()));
    }
    Some(entries)
}

/// Snappy: pieces of text, and references to text that came before.
fn decompress(block: &[u8]) -> Option<Vec<u8>> {
    let mut block = Reader(block);
    let length = block.varint()?;
    let mut text = Vec::new();
    while let Some(tag) = block.byte() {
        let size = usize::from(tag >> 2);
        let (length, distance) = match tag & 3 {
            0 => {
                // The size of a longer piece is in the one to four bytes that follow.
                let size = if size < 60 {
                    size
                } else {
                    block.number(size - 59)?
                };
                text.extend_from_slice(block.take(size + 1)?);
                continue;
            }
            1 => ((size & 7) + 4, (size >> 3) << 8 | block.number(1)?),
            2 => (size + 1, block.number(2)?),
            _ => (size + 1, block.number(4)?),
        };
        let start = text
            .len()
            .checked_sub(distance)
            .filter(|start| *start < text.len())?;
        // The piece may repeat itself, so every byte is needed for the ones behind it.
        for index in start..start + length {
            text.push(text[index]);
        }
    }
    (text.len() == length).then_some(text)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|byte| byte[0])
    }

    /// A number in this many bytes, the lowest first.
    fn number(&mut self, length: usize) -> Option<usize> {
        let bytes = self.take(length)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0, |number, byte| number << 8 | usize::from(*byte)),
        )
    }

    /// A number in groups of seven bits, the lowest first. The highest bit of a byte says that
    /// another one follows.
    fn varint(&mut self) -> Option<usize> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            number |= usize::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(number);
            }
        }
        None
    }

    /// Bytes with their number in front.
    fn sized(&mut self) -> Option<&'a [u8]> {
        let length = self.varint()?;
        self.take(length)
    }
}
