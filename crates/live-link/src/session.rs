//! What is known about one running CK3, and how the character whose window is open is found in it.

use std::collections::{BTreeSet, HashMap};

use crate::engine::Clock;
use crate::error::{Error, Result, optional};
use crate::genes::GeneCatalog;
use crate::image::{
    CHARACTER, DATABASE, GUI_WINDOW, HANDLER, IDLER, IDLER_GFX, Image, STATES, WINDOW, u64_at,
};
use crate::layout::Layout;
use crate::process::{Memory, USER_SPACE, find_instances};
use crate::{Game, Target};

/// How long the poll waits before it searches the heap, counted from the moment when nothing else
/// led to a character any more. Each further search waits twice as long.
const HEAP_SEARCH_PAUSE: i64 = 30_000;
const MAX_HEAP_SEARCH_PAUSE: i64 = 120_000;
const STATIC_SEARCH_PAUSE: i64 = 5_000;
const MAX_DATABASE: u32 = 0x100_0000;
const MAX_NAME: u64 = 120;

/// Everything that has to be the same in two readings of the same character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    pid: u32,
    id: u32,
    character: u64,
    window: u64,
    dna: u64,
    gene_count: usize,
    catalog_hash: String,
    exe_hash: String,
}

/// The open character as it was read.
pub(crate) struct Character {
    pub fingerprint: Fingerprint,
    pub name: String,
    pub raw: Vec<u8>,
}

impl Character {
    /// Where the game keeps the bytes of the DNA.
    pub fn dna_address(&self) -> u64 {
        self.fingerprint.dna
    }

    pub fn target(&self) -> Target {
        Target {
            id: self.fingerprint.id,
            name: self.name.clone(),
        }
    }
}

#[derive(Clone)]
struct HeapObjects {
    windows: Vec<u64>,
    databases: Vec<u64>,
}

pub(crate) struct Session {
    pub game: Game,
    pub catalog: GeneCatalog,
    pub image: Image,
    pub layout: Layout,
    exe_hash: String,
    clock: Clock,
    /// Where the window's GUI was found last.
    gui_offset: Option<u32>,
    heap: Option<HeapObjects>,
    /// When the poll may search the heap, and how long it waits for that. `None` while it gets on
    /// without a search.
    heap_search: Option<(i64, i64)>,
    /// The classes without a static pointer, and when the poll may look for one again.
    static_failures: HashMap<&'static str, i64>,
}

impl Session {
    pub fn new(
        game: Game,
        catalog: GeneCatalog,
        image: Image,
        layout: Layout,
        exe_hash: String,
        clock: Clock,
    ) -> Self {
        Self {
            game,
            catalog,
            image,
            layout,
            exe_hash,
            clock,
            gui_offset: None,
            heap: None,
            heap_search: None,
            static_failures: HashMap::new(),
        }
    }

    /// Lets the next poll look for static pointers again without waiting.
    pub fn forget_static_failures(&mut self) {
        self.static_failures.clear();
    }

    /// `background` marks the poll, which waits between searches that failed.
    pub fn read_character(&mut self, memory: &Memory, background: bool) -> Result<Character> {
        let had_heap_objects = self.heap.is_some();
        let error = match self.read_once(memory, background, true) {
            Err(error @ Error::NoCharacter(_)) if had_heap_objects => error,
            result => return result,
        };
        /* CK3 can recreate its window and database objects while the executable stays the same, for
        example for another save. Retry once without trusting the ones found earlier; never retry an
        ambiguous identity. A closed window is common while polling, so the poll keeps checking the
        known objects for a reopened window and leaves each search to its pause: seconds for the
        static pointers, longer for the heap. */
        let now = (self.clock)();
        let search_heap = !background || self.may_search_heap();
        let search_statics = self
            .static_failures
            .values()
            .any(|retry_at| now >= *retry_at);
        if !search_heap && !search_statics {
            return Err(error);
        }
        let known = self.heap.take_if(|_| search_heap);
        let result = self.read_once(memory, background, false);
        match &result {
            // The next request may find a window among these objects without a search.
            Err(error) if error.is_stopped() => self.heap = self.heap.take().or(known),
            Err(_) if !background => self.heap = None,
            _ => {}
        }
        result
    }

    /// `trust_heap` prefers objects already found on the heap to another search for static pointers.
    fn read_once(
        &mut self,
        memory: &Memory,
        background: bool,
        trust_heap: bool,
    ) -> Result<Character> {
        let (candidates, windows) = self.find_candidates(memory, background, trust_heap)?;
        let mut databases = Vec::new();
        for database in candidates {
            databases.extend(optional(self.database_slots(memory, database))?.flatten());
        }
        if databases.is_empty() {
            return Err(Error::NoCharacter(
                "CK3’s character database is unavailable. Load a save first.",
            ));
        }
        let mut matches = BTreeSet::new();
        let mut closed = false;
        for window in windows {
            // Objects on the heap can keep a virtual table after the game has discarded them.
            let shown = self.find_shown_characters(memory, window, &databases, &mut matches);
            closed |= optional(shown)? == Some(true);
        }
        let (id, character, window) = match (matches.pop_first(), matches.is_empty()) {
            (Some(shown), true) => shown,
            (Some(_), false) => {
                return Err(Error::Ambiguous(
                    "CK3 reported more than one possible selected character. Close and reopen its character window; Live Game Link will not guess.",
                ));
            }
            (None, _) if closed => {
                return Err(Error::NoCharacter(
                    "The CK3 character window is closed. Open the character you want to use.",
                ));
            }
            (None, _) => {
                return Err(Error::NoCharacter(
                    "The CK3 character window does not show a character whose identity can be verified. Reopen it and try again.",
                ));
            }
        };
        let [dna, counts] = memory.words(character + u64::from(self.layout.dna_offset))?;
        let (count, capacity) = (counts as u32, (counts >> 32) as u32);
        let gene_count = self.catalog.genes.len();
        if !USER_SPACE.contains(&dna) || count != capacity || count as usize != gene_count {
            return Err(format!("The live DNA array ({count} genes) does not match the installation catalog ({gene_count} genes). Wait for CK3 and its enabled mods to finish loading, then reopen the character window.").into());
        }
        let raw = memory.bytes(dna, gene_count * 4)?;
        let name = read_name(memory, character)?.unwrap_or_else(|| format!("Character {id}"));
        let fingerprint = Fingerprint {
            pid: self.game.pid,
            id,
            character,
            window,
            dna,
            gene_count,
            catalog_hash: self.catalog.hash.clone(),
            exe_hash: self.exe_hash.clone(),
        };
        self.heap_search = None;
        Ok(Character {
            fingerprint,
            name,
            raw,
        })
    }

    /// The array of a character database, and how many characters fit into it.
    fn database_slots(&self, memory: &Memory, database: u64) -> Result<Option<(u64, u32)>> {
        if !self.image.is_a(memory, database, DATABASE)? {
            return Ok(None);
        }
        let [slots, sizes] = memory.words(database + 0x20)?;
        let capacity = (sizes >> 32) as u32;
        let usable = USER_SPACE.contains(&slots) && (1..=MAX_DATABASE).contains(&capacity);
        Ok(usable.then_some((slots, capacity)))
    }

    /// Adds each character that `window` shows to `matches`: its ID, its address and the window.
    /// Returns whether the window is closed.
    fn find_shown_characters(
        &mut self,
        memory: &Memory,
        window: u64,
        databases: &[(u64, u32)],
        matches: &mut BTreeSet<(u32, u64, u64)>,
    ) -> Result<bool> {
        let vtable = self.image.base + u64::from(self.layout.window_vtable);
        if memory.words(window)? != [vtable] {
            return Ok(false);
        }
        let Some(opacity) = self.read_opacity(memory, window)? else {
            return Ok(false);
        };
        if opacity <= 0.01 {
            return Ok(true);
        }
        for &(slots, capacity) in databases {
            for id_offset in &self.layout.id_offsets {
                let id = memory.u32(window + u64::from(*id_offset))?;
                let index = id & 0xff_ffff;
                if id == 0 || id == u32::MAX || index >= capacity {
                    continue;
                }
                /* Every candidate must resolve through CK3's own database to a character whose own
                ID agrees. Never select the first merely plausible field. */
                let slot = slots + u64::from(index) * 16 + 8;
                if let Some(character) = memory.pointer(slot)?
                    && optional(memory.u32(character + 0x18))? == Some(id)
                    && self.image.is_a(memory, character, CHARACTER)?
                {
                    matches.insert((id, character, window));
                }
            }
        }
        Ok(false)
    }

    /// How visible the GUI of a character window is. `None` if the window has no GUI.
    fn read_opacity(&mut self, memory: &Memory, window: u64) -> Result<Option<f32>> {
        let bytes = memory.bytes(window, 0x408)?;
        let known = [
            self.gui_offset.unwrap_or(self.layout.gui_offset),
            self.layout.gui_offset,
        ];
        let others = (0x18..=0x400)
            .step_by(8)
            .filter(|offset| !known.contains(offset));
        let mut found: Option<(u64, f32, u32)> = None;
        for offset in known.into_iter().chain(others) {
            let Some(gui) = u64_at(&bytes, offset as usize) else {
                continue;
            };
            if !USER_SPACE.contains(&gui) || !self.image.is_a(memory, gui, GUI_WINDOW)? {
                continue;
            }
            let opacity = memory.u32(gui + u64::from(self.layout.opacity_offset))?;
            let opacity = f32::from_bits(opacity);
            if !(0.0..=1.001).contains(&opacity) {
                continue;
            }
            if found.is_some_and(|(other, ..)| other != gui) {
                return Err(Error::Ambiguous(
                    "CK3 reported more than one possible character-window GUI. Live Game Link will not guess.",
                ));
            }
            found = Some((gui, opacity, offset));
            if known.contains(&offset) {
                break;
            }
        }
        let Some((_, opacity, offset)) = found else {
            return Ok(None);
        };
        self.gui_offset = Some(offset);
        Ok(Some(opacity))
    }

    /// The character databases and the character windows that the running game may use.
    fn find_candidates(
        &mut self,
        memory: &Memory,
        background: bool,
        trust_heap: bool,
    ) -> Result<(Vec<u64>, Vec<u64>)> {
        let heap = self.heap.as_ref().filter(|_| trust_heap);
        let has_windows = heap.is_some_and(|heap| !heap.windows.is_empty());
        let has_databases = heap.is_some_and(|heap| !heap.databases.is_empty());
        let state = self.static_object(memory, &STATES, background, has_windows)?;
        if state.is_some_and(|(_, state)| state != IDLER) {
            // No character window can exist now, so there is nothing to search for.
            self.heap_search = None;
            return Err(Error::NoCharacter(
                "No game is running in CK3. Load a save first.",
            ));
        }
        let window = match state {
            Some((idler, _)) => optional(self.window_of(memory, idler))?.flatten(),
            None => None,
        };
        let database = self.static_object(memory, &[DATABASE], background, has_databases)?;
        let database = database.map(|(database, _)| database);
        if let (Some(database), Some(window)) = (database, window) {
            self.heap_search = None;
            return Ok((vec![database], vec![window]));
        }
        /* One of them is missing for a moment when a game begins or ends, and in a build that keeps
        its pointers elsewhere. For that build the heap is searched. A match there is only a
        candidate: its virtual table, visible GUI, shown ID, and the class, own ID and database slot
        of the character are all checked before it is used. */
        let heap = self.heap_objects(memory, background)?;
        Ok((
            database.map_or(heap.databases, |database| vec![database]),
            window.map_or(heap.windows, |window| vec![window]),
        ))
    }

    fn window_of(&self, memory: &Memory, idler: u64) -> Result<Option<u64>> {
        let Some(gfx) = self.image.field(memory, idler, IDLER_GFX, 0x100)? else {
            return Ok(None);
        };
        let Some(handler) = self.image.field(memory, gfx, HANDLER, 0x200)? else {
            return Ok(None);
        };
        self.image.field(memory, handler, WINDOW, 0x1000)
    }

    /// Looks for a static pointer, which reads all variables of CK3 and every page they point to.
    ///
    /// Builds without these pointers can never answer, so a failed search is remembered: objects
    /// already found on the heap are used first, and the poll waits before it searches again.
    fn static_object(
        &mut self,
        memory: &Memory,
        classes: &[&'static str],
        background: bool,
        prefer_heap: bool,
    ) -> Result<Option<(u64, &'static str)>> {
        if let Some(retry_at) = self.static_failures.get(classes[0])
            && (prefer_heap || background && (self.clock)() < *retry_at)
        {
            return Ok(None);
        }
        let object = optional(self.image.static_object(memory, classes))?.flatten();
        if object.is_some() {
            self.static_failures.remove(classes[0]);
        } else {
            self.static_failures
                .insert(classes[0], (self.clock)() + STATIC_SEARCH_PAUSE);
        }
        Ok(object)
    }

    /// Whether the poll has waited long enough to search the heap. The first question begins the
    /// wait.
    fn may_search_heap(&mut self) -> bool {
        let now = (self.clock)();
        let first = (now + HEAP_SEARCH_PAUSE, HEAP_SEARCH_PAUSE);
        now >= self.heap_search.get_or_insert(first).0
    }

    /// Searches the heap and remembers what it found.
    fn heap_objects(&mut self, memory: &Memory, background: bool) -> Result<HeapObjects> {
        if let Some(heap) = &self.heap {
            return Ok(heap.clone());
        }
        if background && !self.may_search_heap() {
            return Err("CK3 interface discovery is waiting to retry.".into());
        }
        let window = self.image.base + u64::from(self.layout.window_vtable);
        let found = find_instances(memory, [window, self.image.vtable(DATABASE)?]);
        if !found.as_ref().is_err_and(Error::is_stopped) {
            let longer = |(_, pause): (i64, i64)| (pause * 2).min(MAX_HEAP_SEARCH_PAUSE);
            let pause = self.heap_search.map_or(HEAP_SEARCH_PAUSE, longer);
            self.heap_search = Some(((self.clock)() + pause, pause));
        }
        let [windows, databases] = found?;
        Ok(self.heap.insert(HeapObjects { windows, databases }).clone())
    }
}

/// The name of a character, which can also be the key of its translation.
fn read_name(memory: &Memory, character: u64) -> Result<Option<String>> {
    // Names of up to 15 bytes are stored in place, longer ones behind a pointer.
    let in_place = character + 0x20;
    let [pointer, _, length, capacity] = memory.words(in_place)?;
    let address = if capacity < 16 { in_place } else { pointer };
    if !(1..=MAX_NAME).contains(&length)
        || length > capacity
        || capacity > 0x1_0000
        || !USER_SPACE.contains(&address)
    {
        return Ok(None);
    }
    let bytes = memory.bytes(address, length as usize)?;
    let name: String = String::from_utf8_lossy(&bytes)
        .chars()
        .filter(|letter| !letter.is_control())
        .collect();
    let name = name.trim();
    Ok((!name.is_empty()).then(|| name.to_owned()))
}
