//! A small simulated CK3 for the tests: an executable with real headers, type information and code,
//! its objects in memory, and an installation in a temporary folder.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::{env, fs};

use crate::Game;
use crate::engine::Engine;
use crate::image::{CHARACTER, DATABASE, GUI_WINDOW, HANDLER, IDLER, IDLER_GFX, MENU, WINDOW};
use crate::process::{Access, Process, Region, Stop, USER_SPACE, lock};

pub(crate) const BASE: u64 = 0x1_4000_0000;
pub(crate) const TEXT: u64 = BASE + 0x1000;
pub(crate) const RDATA: u64 = BASE + 0x2000;
pub(crate) const DATA: u64 = BASE + 0x9000;
const IMAGE_SIZE: u64 = 0xa000;
/// The entry of “dna” in the table of save keywords.
pub(crate) const DNA_KEYWORD: u64 = RDATA + 0x2000 + 10 * 16;
/// The static pointers to the idler and the database.
pub(crate) const STATICS: [u64; 2] = [DATA, DATA + 8];
/// The virtual table that a character window has for its second base class.
pub(crate) const SECOND_WINDOW_VTABLE: u64 = RDATA + 0x200;

pub(crate) const IDLER_OBJECT: u64 = 0x500_0000;
const GFX_OBJECT: u64 = 0x510_0000;
pub(crate) const HANDLER_OBJECT: u64 = 0x520_0000;
pub(crate) const WINDOW_OBJECT: u64 = 0x530_0000;
pub(crate) const CHARACTER_OBJECT: u64 = 0x540_0000;
pub(crate) const DNA: u64 = 0x550_0000;
pub(crate) const GUI_OBJECT: u64 = 0x560_0000;
pub(crate) const DATABASE_OBJECT: u64 = 0x600_0000;
pub(crate) const SLOTS: u64 = 0x610_0000;

/// The fields of a window that can hold the shown ID.
pub(crate) const SHOWN_IDS: [u64; 2] = [0xc8, 0xf8];
pub(crate) const GENE_COUNT: usize = 24;

const CLASSES: [&str; 8] = [
    WINDOW, CHARACTER, IDLER, DATABASE, IDLER_GFX, HANDLER, GUI_WINDOW, MENU,
];

/// The sections: name, address, position in the file, size in the file and size in memory.
const SECTIONS: [(&str, u64, usize, usize, usize); 3] = [
    (".text", TEXT, 0x400, 0x1000, 0x1000),
    (".rdata", RDATA, 0x1400, 0x6000, 0x6000),
    (".data", DATA, 0x7400, 0xc00, 0x1000),
];

/// A request that nothing ends early.
pub(crate) static RUNNING: LazyLock<Stop> = LazyLock::new(Stop::default);

/// The virtual table of a simulated class.
pub(crate) fn vtable(class: &str) -> u64 {
    let index = CLASSES.iter().position(|known| *known == class).unwrap();
    RDATA + index as u64 * 0x400 + 0x100
}

pub(crate) struct TestFolder(PathBuf);

impl TestFolder {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("live-link-test-{}-{count}", std::process::id());
        // The variable can have a short name like RUNNER~1, but the path of a process has none.
        let temporary = fs::canonicalize(env::temp_dir()).unwrap();
        let temporary = temporary.to_str().unwrap().trim_start_matches(r"\\?\");
        let path = PathBuf::from(temporary).join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct Simulation {
    pub folder: TestFolder,
    pub game: Game,
    state: Arc<Mutex<State>>,
    held_write: Arc<Mutex<Option<HeldWrite>>>,
    clock: Arc<AtomicI64>,
}

/// Tells that a write has begun, and hears when it may go on.
type HeldWrite = (Sender<()>, Receiver<()>);

impl Simulation {
    pub fn new() -> Self {
        let folder = TestFolder::new();
        let shapes: String = (0..20)
            .map(|index| {
                format!("gene_shape_{index}={{shape_neg={{index=0}}shape_pos={{index=1}}}}")
            })
            .collect();
        let genes = "game/common/genes";
        folder.write(
            &format!("{genes}/00_genes_color.txt"),
            "color_genes={hair_color={}skin_color={}eye_color={}}",
        );
        folder.write(
            &format!("{genes}/01_genes_morph.txt"),
            format!("morph_genes={{{shapes}}}"),
        );
        folder.write(
            &format!("{genes}/02_genes_accessories_misc.txt"),
            "accessory_genes={eye_accessory={none={index=0}}}",
        );
        let executable = executable();
        folder.write("binaries/ck3.exe", &executable);
        let path = folder.path(r"binaries\ck3.exe");
        let game = Game {
            pid: 42,
            executable: path.to_str().unwrap().to_owned(),
        };
        let state = Arc::new(Mutex::new(State::new(&executable)));
        Self {
            folder,
            game,
            state,
            held_write: Arc::default(),
            clock: Arc::new(AtomicI64::new(10_000)),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Calls `hook` whenever the game is used. It can change the game meanwhile.
    pub fn on_event(&self, hook: impl FnMut(&mut State, Event) + Send + 'static) {
        self.state().hook = Some(Box::new(hook));
    }

    /// Lets the next write take as long as the test needs. The receiver tells that it has begun,
    /// and the sender lets it go on.
    pub fn hold_write(&self) -> (Receiver<()>, Sender<()>) {
        let (begun, has_begun) = channel();
        let (go_on, may_go_on) = channel();
        *lock(&self.held_write) = Some((begun, may_go_on));
        (has_begun, go_on)
    }

    pub fn cache_file(&self) -> PathBuf {
        self.folder.path("settings/live-layout-cache.json")
    }

    /// An engine for this game. It looks for the configuration of mods in the folder `user`.
    pub fn engine(&self) -> Engine {
        self.engines()()
    }

    /// Creates such engines.
    pub fn engines(&self) -> impl Fn() -> Engine + Send + Sync + use<> {
        let (state, clock) = (self.state.clone(), self.clock.clone());
        let held_write = self.held_write.clone();
        let (user_data, cache_file) = (self.folder.path("user"), self.cache_file());
        move || {
            let (state, clock) = (state.clone(), clock.clone());
            let held_write = held_write.clone();
            let open = move |_: &Game, access| {
                let mut opened = lock(&state);
                opened.opened.push(access);
                opened.notify(Event::Opened(access));
                opened.open_handles += 1;
                Ok(Box::new(SimulatedProcess {
                    state: state.clone(),
                    held_write: held_write.clone(),
                    access,
                }) as Box<dyn Process>)
            };
            let clock = Arc::new(move || clock.load(Ordering::Relaxed));
            Engine::with(
                Box::new(open),
                clock,
                vec![user_data.clone()],
                cache_file.clone(),
            )
        }
    }

    pub fn process(&self) -> SimulatedProcess {
        self.state().open_handles += 1;
        SimulatedProcess {
            state: self.state.clone(),
            held_write: self.held_write.clone(),
            access: Access::Read,
        }
    }

    pub fn pass_seconds(&self, seconds: i64) {
        self.clock.fetch_add(seconds * 1000, Ordering::Relaxed);
    }

    /// Makes every setup fail, because the gene files that the game uses are not certain.
    pub fn lose_mod(&self) {
        self.folder.write(
            "user/dlc_load.json",
            r#"{ "enabled_mods": ["mod/lost.mod"] }"#,
        );
    }

    pub fn find_mod(&self) {
        fs::remove_file(self.folder.path("user/dlc_load.json")).unwrap();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Opened(Access),
    Read,
    /// Something was written, and the caller does not know yet with which result.
    Written,
    /// The search of the heap goes on.
    Searched,
}

type Hook = Box<dyn FnMut(&mut State, Event) + Send>;

struct Block {
    bytes: Vec<u8>,
    /// Whether the search of the heap looks here.
    private: bool,
}

pub(crate) struct State {
    blocks: BTreeMap<u64, Block>,
    /// Where the image is said to be.
    pub base: u64,
    pub opened: Vec<Access>,
    pub open_handles: usize,
    pub reads: Vec<(u64, usize)>,
    pub writes: Vec<(u64, Vec<u8>)>,
    /// How many of the next writes stop after two bytes.
    pub broken_writes: usize,
    /// Whether the heap has no end.
    pub endless_heap: bool,
    pub heap_searches: usize,
    hook: Option<Hook>,
}

impl State {
    fn new(executable: &[u8]) -> Self {
        let mut state = Self {
            blocks: BTreeMap::new(),
            base: BASE,
            opened: Vec::new(),
            open_handles: 0,
            reads: Vec::new(),
            writes: Vec::new(),
            broken_writes: 0,
            endless_heap: false,
            heap_searches: 0,
            hook: None,
        };
        for (_, address, position, stored, mapped) in SECTIONS {
            let mut bytes = executable[position..position + stored].to_vec();
            bytes.resize(mapped, 0);
            state.blocks.insert(
                address,
                Block {
                    bytes,
                    private: false,
                },
            );
        }
        for (address, class) in [
            (IDLER_OBJECT, IDLER),
            (GFX_OBJECT, IDLER_GFX),
            (HANDLER_OBJECT, HANDLER),
            (CHARACTER_OBJECT, CHARACTER),
            (DATABASE_OBJECT, DATABASE),
        ] {
            state.add_object(address, class);
        }
        state.add_window(WINDOW_OBJECT, GUI_OBJECT, 1);
        state.put_word(IDLER_OBJECT + 0x10, GFX_OBJECT);
        state.put_word(GFX_OBJECT + 0x20, HANDLER_OBJECT);
        state.put_word(HANDLER_OBJECT + 0x30, WINDOW_OBJECT);
        state.add_block(SLOTS, 0x4000);
        state.put_word(DATABASE_OBJECT + 0x20, SLOTS);
        state.put_u32(DATABASE_OBJECT + 0x2c, 16);
        state.put_u32(CHARACTER_OBJECT + 0x18, 1);
        state.put_word(SLOTS + 16 + 8, CHARACTER_OBJECT);
        state.add_block(DNA, 0x1000);
        state.put_word(CHARACTER_OBJECT + 0x160, DNA);
        state.put_u32(CHARACTER_OBJECT + 0x168, GENE_COUNT as u32);
        state.put_u32(CHARACTER_OBJECT + 0x16c, GENE_COUNT as u32);
        let genes = (0..GENE_COUNT as u8).flat_map(|gene| match gene {
            0..3 => [gene, 20, 30, 40],
            23 => [0; 4],
            _ => [1, 100 + gene, 0, 80],
        });
        state.put(DNA, &genes.collect::<Vec<_>>());
        state.put(CHARACTER_OBJECT + 0x20, b"Aella");
        state.put_word(CHARACTER_OBJECT + 0x30, 5);
        state.put_word(CHARACTER_OBJECT + 0x38, 15);
        state
    }

    /// Adds memory that belongs to the game's heap.
    pub fn add_block(&mut self, address: u64, size: usize) {
        self.blocks.insert(
            address,
            Block {
                bytes: vec![0; size],
                private: true,
            },
        );
    }

    pub fn add_object(&mut self, address: u64, class: &str) {
        self.add_block(address, 0x1000);
        self.put_word(address, vtable(class));
    }

    /// Adds an open character window that shows the character with this ID.
    pub fn add_window(&mut self, window: u64, gui: u64, id: u32) {
        self.add_object(window, WINDOW);
        self.add_object(gui, GUI_WINDOW);
        self.put_word(window + 0x60, gui);
        self.put_u32(window + SHOWN_IDS[0], id);
        self.set_opacity(gui, 1.0);
    }

    pub fn set_opacity(&mut self, gui: u64, opacity: f32) {
        self.put_u32(gui + 0x108, opacity.to_bits());
    }

    /// Moves an object. The memory at the old address keeps its bytes but is no object any more.
    pub fn move_object(&mut self, from: u64, to: u64) {
        let bytes = self.blocks[&from].bytes.clone();
        self.blocks.insert(
            to,
            Block {
                bytes,
                private: true,
            },
        );
        self.put_word(from, 0);
    }

    /// Whether the search of the heap can find the block at `address`.
    pub fn set_private(&mut self, address: u64, private: bool) {
        self.blocks.get_mut(&address).unwrap().private = private;
    }

    pub fn put(&mut self, address: u64, bytes: &[u8]) {
        self.memory(address, bytes.len())
            .unwrap()
            .copy_from_slice(bytes);
    }

    pub fn put_word(&mut self, address: u64, word: u64) {
        self.put(address, &word.to_le_bytes());
    }

    pub fn word(&mut self, address: u64) -> u64 {
        let word = self.memory(address, 8).unwrap();
        u64::from_le_bytes(word.try_into().unwrap())
    }

    pub fn put_u32(&mut self, address: u64, value: u32) {
        self.put(address, &value.to_le_bytes());
    }

    pub fn dna(&mut self) -> Vec<u8> {
        self.memory(DNA, GENE_COUNT * 4).unwrap().to_vec()
    }

    /// How often all variables were read, which looks for a static pointer.
    pub fn static_searches(&self) -> usize {
        self.reads
            .iter()
            .filter(|read| **read == (DATA, 0x1000))
            .count()
    }

    /// How often the code was read, which finds out the layout.
    pub fn layout_searches(&self) -> usize {
        self.reads
            .iter()
            .filter(|read| **read == (TEXT, 0x1000))
            .count()
    }

    /// How often everything about the game was found out from the start.
    pub fn setups(&self) -> usize {
        self.reads
            .iter()
            .filter(|read| **read == (DATA, 0xc00))
            .count()
    }

    fn memory(&mut self, address: u64, size: usize) -> Option<&mut [u8]> {
        let (start, block) = self.blocks.range_mut(..=address).next_back()?;
        let offset = (address - start) as usize;
        block.bytes.get_mut(offset..offset.checked_add(size)?)
    }

    fn notify(&mut self, event: Event) {
        if let Some(mut hook) = self.hook.take() {
            hook(self, event);
            self.hook.get_or_insert(hook);
        }
    }
}

pub(crate) struct SimulatedProcess {
    state: Arc<Mutex<State>>,
    held_write: Arc<Mutex<Option<HeldWrite>>>,
    access: Access,
}

impl Process for SimulatedProcess {
    fn base(&self) -> u64 {
        lock(&self.state).base
    }

    fn size(&self) -> u64 {
        IMAGE_SIZE
    }

    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let mut state = lock(&self.state);
        state.reads.push((address, buffer.len()));
        state.notify(Event::Read);
        let memory = state.memory(address, buffer.len());
        memory.is_some_and(|memory| {
            buffer.copy_from_slice(memory);
            true
        })
    }

    fn write(&self, address: u64, bytes: &[u8]) -> bool {
        assert_eq!(
            self.access,
            Access::Write,
            "the game was opened for reading only"
        );
        let held = lock(&self.held_write).take();
        if let Some((begun, may_go_on)) = held {
            begun.send(()).unwrap();
            let _ = may_go_on.recv();
        }
        let mut state = lock(&self.state);
        state.writes.push((address, bytes.to_vec()));
        let is_broken = state.broken_writes > 0;
        if is_broken {
            state.broken_writes -= 1;
        }
        state.put(address, if is_broken { &bytes[..2] } else { bytes });
        state.notify(Event::Written);
        !is_broken
    }

    fn region(&self, address: u64) -> Option<Region> {
        let mut state = lock(&self.state);
        if address == USER_SPACE.start {
            state.heap_searches += 1;
        }
        state.notify(Event::Searched);
        if state.endless_heap {
            return Some(Region {
                base: address,
                size: 0x1000,
                private: true,
            });
        }
        let next = state
            .blocks
            .iter()
            .find(|(start, block)| address < **start + block.bytes.len() as u64);
        let (start, block) = next?;
        Some(if address < *start {
            Region {
                base: address,
                size: start - address,
                private: false,
            }
        } else {
            Region {
                base: *start,
                size: block.bytes.len() as u64,
                private: block.private,
            }
        })
    }

    fn in_ram(&self, _: u64, count: usize) -> Vec<bool> {
        vec![true; count]
    }
}

impl Drop for SimulatedProcess {
    fn drop(&mut self) {
        lock(&self.state).open_handles -= 1;
    }
}

/// Builds the file `ck3.exe`.
fn executable() -> Vec<u8> {
    let mut file = vec![0; 0x8000];
    let mut put = |position: usize, bytes: &[u8]| {
        file[position..position + bytes.len()].copy_from_slice(bytes);
    };
    let optional = 0x98;
    put(0, b"MZ");
    put(0x3c, &0x80u32.to_le_bytes());
    put(0x80, b"PE\0\0");
    put(0x84, &0x8664u16.to_le_bytes());
    put(0x86, &(SECTIONS.len() as u16).to_le_bytes());
    put(0x94, &0xf0u16.to_le_bytes());
    put(optional, &0x20bu16.to_le_bytes());
    put(optional + 56, &(IMAGE_SIZE as u32).to_le_bytes());
    for (index, (name, address, position, stored, mapped)) in SECTIONS.into_iter().enumerate() {
        let entry = optional + 0xf0 + index * 40;
        put(entry, name.as_bytes());
        put(entry + 8, &(mapped as u32).to_le_bytes());
        put(entry + 12, &((address - BASE) as u32).to_le_bytes());
        put(entry + 16, &(stored as u32).to_le_bytes());
        put(entry + 20, &(position as u32).to_le_bytes());
        let flags: u32 = if name == ".text" { 0x2000_0000 } else { 0 };
        put(entry + 36, &flags.to_le_bytes());
    }

    let mut put = |address: u64, bytes: &[u8]| {
        let section = SECTIONS
            .into_iter()
            .rfind(|section| section.1 <= address)
            .unwrap();
        put(section.2 + (address - section.1) as usize, bytes);
    };
    let mut locate = |at: u64, vtable: u64, offset: i32, descriptor: u64| {
        put(at, &1u32.to_le_bytes());
        put(at + 4, &offset.to_le_bytes());
        put(at + 12, &((descriptor - BASE) as u32).to_le_bytes());
        put(vtable - 8, &at.to_le_bytes());
        put(vtable, &(TEXT + 0x100).to_le_bytes());
    };
    let descriptor = |index: usize| DATA + 0x400 + index as u64 * 0x80;
    for (index, class) in CLASSES.into_iter().enumerate() {
        locate(vtable(class) - 0x80, vtable(class), 0, descriptor(index));
    }
    locate(
        SECOND_WINDOW_VTABLE - 0x80,
        SECOND_WINDOW_VTABLE,
        16,
        descriptor(0),
    );
    for (index, class) in CLASSES.into_iter().enumerate() {
        put(descriptor(index) + 16, class.as_bytes());
        put(vtable(class) + 4 * 8, &(TEXT + 0x200).to_le_bytes());
    }
    put(vtable(WINDOW) + 19 * 8, &(TEXT + 0x120).to_le_bytes());
    put(vtable(WINDOW) + 59 * 8, &(TEXT + 0x140).to_le_bytes());

    // cmp [rcx+c8h], rdx; sete al; ret
    put(
        TEXT + 0x100,
        &[0x48, 0x39, 0x91, 0xc8, 0, 0, 0, 0x0f, 0x94, 0xc0, 0xc3],
    );
    // mov rbx, rcx; cmp [rbx+f8h], rdx; sete al; ret
    let through_copy = [
        0x48, 0x89, 0xcb, 0x48, 0x39, 0x93, 0xf8, 0, 0, 0, 0x0f, 0x94, 0xc0, 0xc3,
    ];
    put(TEXT + 0x120, &through_copy);
    // xor al, al; ret
    put(TEXT + 0x140, &[0x32, 0xc0, 0xc3]);
    // sub r8d, 500h; je found; xor al, al; ret; nop; found: lea rax, [rcx+160h]; ret
    put(
        TEXT + 0x200,
        &[
            0x41, 0x81, 0xe8, 0x00, 0x05, 0, 0, 0x74, 0x04, 0x32, 0xc0, 0xc3, 0x90,
        ],
    );
    put(TEXT + 0x20d, &[0x48, 0x8d, 0x81, 0x60, 1, 0, 0, 0xc3]);

    let keyword = RDATA + 0x5f00;
    put(keyword, b"dna");
    for index in 0..1000 {
        let entry = RDATA + 0x2000 + index * 16;
        let (token, name) = if index == 10 {
            (0x500, keyword)
        } else {
            (0x300 + index, RDATA)
        };
        put(entry, &token.to_le_bytes());
        put(entry + 8, &name.to_le_bytes());
    }
    put(STATICS[0], &IDLER_OBJECT.to_le_bytes());
    put(STATICS[1], &DATABASE_OBJECT.to_le_bytes());
    file
}

pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = group
            .iter()
            .fold(0u32, |bits, byte| bits << 8 | u32::from(*byte));
        let bits = bits << (8 * (3 - group.len()));
        for digit in 0..4 {
            let value = bits >> (18 - 6 * digit) & 63;
            text.push(if digit > group.len() {
                '='
            } else {
                DIGITS[value as usize].into()
            });
        }
    }
    text
}
