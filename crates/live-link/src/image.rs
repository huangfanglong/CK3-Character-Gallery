//! The executable image of the running game, and the classes that its compiler described in it.

use std::collections::HashMap;

use crate::error::{Result, optional};
use crate::process::{MAX_READ, Memory, PAGE, USER_SPACE};

pub(crate) const CHARACTER: &str = ".?AVCCharacter@@";
pub(crate) const DATABASE: &str = ".?AV?$TPdxRefDatabase@VCCharacter@@$07@@";
pub(crate) const GUI_WINDOW: &str = ".?AVCPdxGuiWindow@@";
pub(crate) const HANDLER: &str = ".?AVCIngameInterfaceHandler@@";
pub(crate) const IDLER: &str = ".?AVCInGameInterfaceIdler@@";
pub(crate) const IDLER_GFX: &str = ".?AVCIngameInterfaceIdlerGfx@@";
pub(crate) const MENU: &str = ".?AVCFrontendInterfaceIdler@@";
pub(crate) const WINDOW: &str = ".?AVCCharacterWindow@@";

/// What CK3 is doing. The same static variable leads to an object of the first class in a running
/// game, of the second one in the main menu, and of the third one while a save is loaded.
///
/// CK3 has a few more, for creating or joining a game. They were never seen in use, so they do not
/// count as an answer.
pub(crate) const STATES: [&str; 3] = [IDLER, MENU, ".?AVCLoadSavegameInterfaceIdler@@"];

/// The other classes whose virtual tables have to be known.
const CLASSES: [&str; 5] = [CHARACTER, DATABASE, HANDLER, IDLER_GFX, WINDOW];

const MAX_IMAGE: u32 = 1024 * 1024 * 1024;
const MAX_SECTIONS: u16 = 96;

pub(crate) struct Section {
    name: String,
    pub address: u64,
    /// The bytes that are stored in the executable.
    size: usize,
    /// The bytes in memory, which can end with zeros that the executable does not store.
    mapped_size: usize,
    pub executable: bool,
}

impl Section {
    fn contains(&self, address: u64, size: usize) -> bool {
        address
            .checked_sub(self.address)
            .is_some_and(|offset| offset.saturating_add(size as u64) <= self.mapped_size as u64)
    }
}

/// A class has one virtual table of its own and more for its further base classes.
pub(crate) struct VTable {
    class: &'static str,
    pub address: u64,
    /// Where the part of the object that uses this table starts.
    pub offset: i32,
}

pub(crate) struct Image {
    pub base: u64,
    size: u64,
    sections: Vec<Section>,
    vtables: Vec<VTable>,
    /// Where the pointers to objects that exist only once were found, by the first possible class.
    statics: HashMap<&'static str, u64>,
}

impl Image {
    /// `executable` is the content of the file that the opened game runs.
    pub fn load(memory: &Memory, executable: &[u8]) -> Result<Self> {
        let base = memory.process.base();
        let (size, sections) = parse_headers(executable, base)?;
        let mut image = Self {
            base,
            size,
            sections,
            vtables: Vec::new(),
            statics: HashMap::new(),
        };
        image.vtables = image.find_vtables(memory)?;
        Ok(image)
    }

    pub fn section(&self, name: &str) -> Result<&Section> {
        let section = self.sections.iter().find(|section| section.name == name);
        Ok(section.ok_or_else(|| format!("CK3’s {name} section is missing."))?)
    }

    /// The part of a section that is stored in the executable.
    pub fn contents(&self, memory: &Memory, section: &Section) -> Result<Vec<u8>> {
        if section.size > MAX_READ {
            return Err(format!("CK3’s {} section is too large to validate.", section.name).into());
        }
        memory.bytes(section.address, section.size)
    }

    /// Whether `address` lies in the section and at least one pointer fits behind it.
    pub fn in_section(&self, address: u64, name: &str) -> bool {
        self.sections
            .iter()
            .any(|section| section.name == name && section.contains(address, 8))
    }

    /// Reads from the image. `None` if the bytes do not lie within one section.
    pub fn bytes(&self, memory: &Memory, address: u64, size: usize) -> Result<Option<Vec<u8>>> {
        if !self
            .sections
            .iter()
            .any(|section| section.contains(address, size))
        {
            return Ok(None);
        }
        memory.bytes(address, size).map(Some)
    }

    fn find_vtables(&self, memory: &Memory) -> Result<Vec<VTable>> {
        let (rdata, data) = (self.section(".rdata")?, self.section(".data")?);
        let constants = self.contents(memory, rdata)?;
        let variables = self.contents(memory, data)?;
        let mut descriptors = HashMap::new();
        /* CK3 keeps its type descriptors in .data. Accept .rdata too for other valid layouts, but
        never assume that both are in the same section. */
        for (section, bytes) in [(data, &variables), (rdata, &constants)] {
            for name in find_all(bytes, b".?AV") {
                memory.stop.check()?;
                let class = CLASSES.into_iter().chain(STATES).find(|class| {
                    let rest = bytes[name..].strip_prefix(class.as_bytes());
                    rest.is_some_and(|rest| rest.starts_with(&[0]))
                });
                if let Some(class) = class
                    && let Some(descriptor) = name.checked_sub(16)
                {
                    let descriptor = section.address - self.base + descriptor as u64;
                    descriptors.insert(descriptor as u32, class);
                }
            }
        }
        // In front of a virtual table is a pointer to a locator, which leads to the descriptor.
        let mut vtables = Vec::new();
        for (index, word) in constants.as_chunks().0.iter().enumerate() {
            if index % 0x1_0000 == 0 {
                memory.stop.check()?;
            }
            let locator = u64::from_le_bytes(*word)
                .checked_sub(rdata.address)
                .and_then(|offset| constants.get(usize::try_from(offset).ok()?..));
            let Some(locator) = locator else { continue };
            if u32_at(locator, 0) != Some(1) {
                continue;
            }
            let class = u32_at(locator, 12).and_then(|descriptor| descriptors.get(&descriptor));
            let first_method = u64_at(&constants, index * 8 + 8);
            if let Some(class) = class
                && let Some(offset) = u32_at(locator, 4)
                && first_method.is_some_and(|method| self.in_section(method, ".text"))
            {
                let address = rdata.address + index as u64 * 8 + 8;
                vtables.push(VTable {
                    class,
                    address,
                    offset: offset.cast_signed(),
                });
            }
        }
        Ok(vtables)
    }

    pub fn vtables(&self, class: &str) -> impl Iterator<Item = &VTable> {
        self.vtables
            .iter()
            .filter(move |vtable| vtable.class == class)
    }

    /// The table of the class itself, which its objects start with.
    pub fn vtable(&self, class: &str) -> Result<u64> {
        let mut own = self.vtables(class).filter(|vtable| vtable.offset == 0);
        let problem = match (own.next(), own.next()) {
            (Some(vtable), None) => return Ok(vtable.address),
            (None, _) => "unavailable",
            _ => "ambiguous",
        };
        let message =
            format!("CK3’s {class} vtable is {problem}. Open a saved game and try again.");
        Err(message.into())
    }

    /// Whether `object` is an object of `class` according to the type information in the image.
    pub fn is_a(&self, memory: &Memory, object: u64, class: &str) -> Result<bool> {
        let Some(vtable) = memory.pointer(object)? else {
            return Ok(false);
        };
        if !self.in_section(vtable, ".rdata") {
            return Ok(false);
        }
        // The locator is not part of the table and can live elsewhere.
        let locator = self
            .bytes(memory, vtable - 8, 8)?
            .and_then(|word| u64_at(&word, 0));
        let Some(locator) = locator else {
            return Ok(false);
        };
        let Some(locator) = self.bytes(memory, locator, 16)? else {
            return Ok(false);
        };
        let (Some(1), Some(descriptor)) = (u32_at(&locator, 0), u32_at(&locator, 12)) else {
            return Ok(false);
        };
        let name = self.base + u64::from(descriptor) + 16;
        let name = self.bytes(memory, name, class.len() + 1)?;
        Ok(name.is_some_and(|name| name.strip_suffix(&[0]) == Some(class.as_bytes())))
    }

    /// The object of one of `classes` that exists only once and that a static variable points to,
    /// with its class.
    pub fn static_object(
        &mut self,
        memory: &Memory,
        classes: &[&'static str],
    ) -> Result<Option<(u64, &'static str)>> {
        if let Some(variable) = self.statics.remove(classes[0])
            && let Some(object) = self.object_behind(memory, variable, classes)?
        {
            self.statics.insert(classes[0], variable);
            return Ok(Some(object));
        }
        let Some(variable) = self.find_static(memory, classes)? else {
            return Ok(None);
        };
        self.statics.insert(classes[0], variable);
        self.object_behind(memory, variable, classes)
    }

    fn object_behind(
        &self,
        memory: &Memory,
        variable: u64,
        classes: &[&'static str],
    ) -> Result<Option<(u64, &'static str)>> {
        let Some(object) = memory.pointer(variable)? else {
            return Ok(None);
        };
        let Some(vtable) = memory.pointer(object)? else {
            return Ok(None);
        };
        let mut classes = classes.iter().copied();
        let class = classes.find(|class| self.vtable(class) == Ok(vtable));
        Ok(class.map(|class| (object, class)))
    }

    /// The only variable that points to an object of one of `classes`. `None` if there are more.
    fn find_static(&self, memory: &Memory, classes: &[&str]) -> Result<Option<u64>> {
        let vtables = classes.iter().map(|class| self.vtable(class));
        let vtables: Vec<u64> = vtables.filter_map(Result::ok).collect();
        if vtables.is_empty() {
            return Ok(None);
        }
        let data = self.section(".data")?;
        if data.mapped_size > MAX_READ {
            return Err("CK3’s mapped .data section is too large to validate.".into());
        }
        /* These pointers can live in the zero-initialized memory behind the bytes that the
        executable stores, so read the section as it is in memory. */
        let variables = memory.bytes(data.address, data.mapped_size)?;
        let image = self.base..self.base + self.size;
        let mut pointers: Vec<(u64, u64)> = (data.address..)
            .step_by(8)
            .zip(variables.as_chunks().0)
            .map(|(variable, word)| (u64::from_le_bytes(*word), variable))
            .filter(|(object, _)| {
                USER_SPACE.contains(object) && object % 8 == 0 && !image.contains(object)
            })
            .collect();
        /* Check all objects of a memory page with one read. Objects are aligned to eight bytes and
        cannot straddle a page, so this keeps every real candidate without hundreds of thousands of
        tiny reads. */
        pointers.sort_unstable();
        let page_of = |object: u64| object / PAGE as u64;
        let mut page = [0; PAGE];
        let mut found = None;
        for objects in pointers.chunk_by(|a, b| page_of(a.0) == page_of(b.0)) {
            let start = page_of(objects[0].0) * PAGE as u64;
            // An unreadable page cannot contain a live object.
            if optional(memory.read(start, &mut page))?.is_none() {
                continue;
            }
            for &(object, variable) in objects {
                let vtable = u64_at(&page, (object - start) as usize);
                let is_match = vtable.is_some_and(|vtable| vtables.contains(&vtable));
                if is_match && found.replace(variable).is_some() {
                    return Ok(None);
                }
            }
        }
        Ok(found)
    }

    /// The only object of `class` that the first `size` bytes of `object` point to.
    pub fn field(
        &self,
        memory: &Memory,
        object: u64,
        class: &str,
        size: u64,
    ) -> Result<Option<u64>> {
        let vtable = self.vtable(class)?;
        let mut found = None;
        for offset in (0..size).step_by(8) {
            if let Some(pointer) = memory.pointer(object + offset)?
                && memory.pointer(pointer)? == Some(vtable)
                && found.replace(pointer).is_some_and(|other| other != pointer)
            {
                return Ok(None);
            }
        }
        Ok(found)
    }
}

/// The size of the image and its sections, for a game that is loaded at `base`.
fn parse_headers(file: &[u8], base: u64) -> Result<(u64, Vec<Section>)> {
    const INVALID: &str = "CK3’s executable is not a valid PE image.";
    let short = |at: usize| {
        let bytes = file.get(at..).and_then(|bytes| bytes.first_chunk());
        bytes.copied().map(u16::from_le_bytes).ok_or(INVALID)
    };
    let word = |at: usize| u32_at(file, at).ok_or(INVALID);

    if file.len() < 0x400 || !file.starts_with(b"MZ") {
        return Err(INVALID.into());
    }
    let header = word(0x3c)? as usize;
    if word(header)?.to_le_bytes() != *b"PE\0\0" || short(header + 4)? != 0x8664 {
        return Err("Only 64-bit CK3 installations are supported.".into());
    }
    let optional = header + 24;
    if short(optional)? != 0x20b {
        return Err("CK3’s executable header is unsupported.".into());
    }
    let count = short(header + 6)?;
    let size = word(optional + 56)?;
    if size == 0 || size > MAX_IMAGE || count > MAX_SECTIONS {
        return Err("CK3’s executable image bounds are invalid.".into());
    }
    let table = optional + usize::from(short(header + 20)?);
    let mut sections = Vec::new();
    for entry in (table..).step_by(40).take(count.into()) {
        let name = file.get(entry..entry + 8).ok_or(INVALID)?;
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        let virtual_size = word(entry + 8)? as usize;
        let rva = word(entry + 12)?;
        let stored_size = word(entry + 16)? as usize;
        let stored_at = word(entry + 20)? as usize;
        let virtual_size = if virtual_size == 0 {
            stored_size
        } else {
            virtual_size
        };
        let mapped_size = virtual_size.max(stored_size);
        let stored_size = virtual_size.min(stored_size);
        if stored_at + stored_size > file.len() || rva as usize + mapped_size > size as usize {
            return Err("CK3’s executable sections are truncated.".into());
        }
        sections.push(Section {
            name: String::from_utf8_lossy(name).into_owned(),
            address: base + u64::from(rva),
            size: stored_size,
            mapped_size,
            executable: word(entry + 36)? & 0x2000_0000 != 0,
        });
    }
    sections.sort_by_key(|section| section.address);
    let image_end = base + u64::from(size);
    let ends: Vec<u64> = sections
        .iter()
        .skip(1)
        .map(|section| section.address)
        .chain([image_end])
        .collect();
    for (section, end) in sections.iter_mut().zip(ends) {
        section.mapped_size = section.mapped_size.min((end - section.address) as usize);
    }
    for name in [".text", ".rdata", ".data"] {
        if !sections.iter().any(|section| section.name == name) {
            return Err(format!("CK3’s {name} section is missing.").into());
        }
    }
    Ok((size.into(), sections))
}

/// Every position of `pattern`, also where it is not aligned.
pub(crate) fn find_all(bytes: &[u8], pattern: &[u8]) -> impl Iterator<Item = usize> {
    let first = pattern[0];
    let candidates = bytes
        .iter()
        .enumerate()
        .filter(move |(_, byte)| **byte == first);
    candidates
        .map(|(at, _)| at)
        .filter(move |at| bytes[*at..].starts_with(pattern))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{
        DATA, DATABASE_OBJECT, IDLER_OBJECT, RDATA, RUNNING, SECOND_WINDOW_VTABLE, STATICS,
        Simulation, WINDOW_OBJECT, vtable,
    };

    /// Loads the image of a simulated game and hands it over together with the game's memory.
    fn with_image(simulation: &Simulation, check: impl FnOnce(&Memory, Image)) {
        let file = std::fs::read(&simulation.game.executable).unwrap();
        let process = simulation.process();
        let memory = Memory::new(&process, &RUNNING);
        check(&memory, Image::load(&memory, &file).unwrap());
    }

    #[test]
    fn finds_classes_by_their_type_information() {
        let simulation = Simulation::new();
        simulation
            .state()
            .put_word(DATABASE_OBJECT + 0x100, SECOND_WINDOW_VTABLE);
        with_image(&simulation, |memory, image| {
            let tables: Vec<_> = image
                .vtables(WINDOW)
                .map(|table| (table.address, table.offset))
                .collect();
            assert_eq!(tables, [(vtable(WINDOW), 0), (SECOND_WINDOW_VTABLE, 16)]);
            assert_eq!(image.vtable(WINDOW), Ok(vtable(WINDOW)));
            for (object, class, expected) in [
                (WINDOW_OBJECT, WINDOW, true),
                (WINDOW_OBJECT, CHARACTER, false),
                (DATABASE_OBJECT + 0x100, WINDOW, true),
                (DATABASE_OBJECT + 0x200, WINDOW, false), // nothing there
                (0x7f00_0000, WINDOW, false),             // not readable
            ] {
                assert_eq!(
                    image.is_a(memory, object, class),
                    Ok(expected),
                    "{object:x} {class}"
                );
            }
        });
    }

    #[test]
    fn a_class_needs_exactly_one_table_of_its_own() {
        let simulation = Simulation::new();
        simulation.state().put_word(vtable(IDLER) - 8, 0);
        simulation
            .state()
            .put_u32(SECOND_WINDOW_VTABLE - 0x80 + 4, 0);
        with_image(&simulation, |_, image| {
            let message = |class| image.vtable(class).unwrap_err().to_string();
            assert!(message(IDLER).contains("vtable is unavailable"));
            assert!(message(WINDOW).contains("vtable is ambiguous"));
        });
    }

    #[test]
    fn finds_static_pointers_with_one_read_for_each_page() {
        let simulation = Simulation::new();
        with_image(&simulation, |memory, mut image| {
            let before = simulation.state().reads.len();
            assert_eq!(image.find_static(memory, &[IDLER]), Ok(Some(STATICS[0])));
            let reads = simulation.state().reads[before..].to_vec();
            assert_eq!(
                reads,
                [
                    (DATA, 0x1000),
                    (IDLER_OBJECT, PAGE),
                    (DATABASE_OBJECT, PAGE)
                ]
            );
            assert_eq!(
                image.static_object(memory, &[DATABASE]),
                Ok(Some((DATABASE_OBJECT, DATABASE)))
            );

            // A second pointer to the same object is one too many.
            simulation.state().put_word(DATA + 0x20, IDLER_OBJECT);
            assert_eq!(image.find_static(memory, &[IDLER]), Ok(None));
        });
    }

    #[test]
    fn finds_static_pointers_behind_the_stored_bytes() {
        let simulation = Simulation::new();
        simulation.state().put_word(STATICS[0], 0);
        simulation.state().put_word(DATA + 0xe00, IDLER_OBJECT);
        with_image(&simulation, |memory, image| {
            assert_eq!(image.find_static(memory, &[IDLER]), Ok(Some(DATA + 0xe00)));
        });
    }

    #[test]
    fn follows_a_static_pointer_that_changed() {
        let simulation = Simulation::new();
        let moved = 0x700_0000;
        with_image(&simulation, |memory, mut image| {
            let found = |object| Ok(Some((object, IDLER)));
            assert_eq!(image.static_object(memory, &[IDLER]), found(IDLER_OBJECT));
            simulation.state().move_object(IDLER_OBJECT, moved);
            assert_eq!(image.static_object(memory, &[IDLER]), Ok(None));
            simulation.state().put_word(DATA + 0x40, moved);
            assert_eq!(image.static_object(memory, &[IDLER]), found(moved));
        });
    }

    #[test]
    fn tells_what_the_game_is_doing() {
        let simulation = Simulation::new();
        let menu = 0x700_0000;
        simulation.state().add_object(menu, MENU);
        simulation.state().put_word(STATICS[0], menu);
        with_image(&simulation, |memory, mut image| {
            assert_eq!(image.static_object(memory, &STATES), Ok(Some((menu, MENU))));
            simulation.state().put_word(STATICS[0], IDLER_OBJECT);
            assert_eq!(
                image.static_object(memory, &STATES),
                Ok(Some((IDLER_OBJECT, IDLER)))
            );
            let searches = simulation.state().static_searches();
            assert_eq!(searches, 1, "it is always the same variable");
        });
    }

    #[test]
    fn reads_only_within_one_section() {
        with_image(&Simulation::new(), |memory, image| {
            let is_readable = |address, size| image.bytes(memory, address, size).unwrap().is_some();
            assert!(is_readable(RDATA, 0x6000));
            assert!(!is_readable(RDATA, 0x6001));
            assert!(is_readable(DATA + 0xff8, 8));
            assert!(!is_readable(DATA + 0xff9, 8));
            assert!(!is_readable(u64::MAX, 8));
        });
    }

    #[test]
    fn refuses_damaged_executables() {
        let simulation = Simulation::new();
        let file = std::fs::read(&simulation.game.executable).unwrap();
        let table = 0x98 + 0xf0;
        let problem = |at: usize, bytes: &[u8]| {
            let mut file = file.clone();
            file[at..at + bytes.len()].copy_from_slice(bytes);
            parse_headers(&file, 0x1_4000_0000)
                .err()
                .map(|error| error.to_string())
        };
        assert_eq!(problem(0, b"MZ"), None);
        for (at, bytes, expected) in [
            (0, &b"ZM"[..], "not a valid PE image"),
            (0x3c, &[0xff; 4], "not a valid PE image"),
            (0x84, &[0x4c, 1], "Only 64-bit"),
            (0x98, &[0x0b, 1], "header is unsupported"),
            (0x98 + 56, &[0; 4], "image bounds are invalid"),
            (0x86, &[97, 0], "image bounds are invalid"),
            (table + 20, &[0xff; 4], "sections are truncated"),
            (table + 12, &[0xff; 4], "sections are truncated"),
            (table, b".code", ".text section is missing"),
        ] {
            let problem = problem(at, bytes).unwrap();
            assert!(problem.contains(expected), "{expected}: {problem}");
        }
        assert!(parse_headers(&file[..0x3ff], 0).is_err());
    }
}
