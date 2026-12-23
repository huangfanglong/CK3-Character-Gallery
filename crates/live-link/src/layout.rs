//! Where a build of CK3 keeps the fields that the link needs, derived from the code of the build.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;

use serde_json::{Value, json};

use crate::error::Result;
use crate::image::{CHARACTER, DATABASE, IDLER, Image, WINDOW, find_all, u64_at};
use crate::process::Memory;
use crate::x64::{Instruction, Mnemonic, Operand, Register, decode};

const RCX: Register = Register {
    number: 1,
    bits: 64,
};
/// The registers that a called function may change.
const VOLATILE: [u8; 7] = [0, 1, 2, 8, 9, 10, 11];

/// Virtual tables do not tell their length, so this many entries are looked at.
const MAX_METHODS: usize = 256;
/// How many instructions of a single method are looked at.
const MAX_METHOD: usize = 40;
/// How many instructions all ways through a dispatcher can have together.
const MAX_DISPATCHER: usize = 8000;
/// How many bytes a dispatcher can jump. What is farther away is another function.
const MAX_JUMP: i64 = 0x8000;

/// Distances are counted from the start of the object that has the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Counted from the start of the image.
    pub window_vtable: u32,
    /// Fields of the character window that can hold the ID of the shown character.
    pub id_offsets: Vec<u32>,
    pub dna_offset: u32,
    pub gui_offset: u32,
    pub opacity_offset: u32,
}

impl Layout {
    pub fn find(memory: &Memory, image: &Image) -> Result<Self> {
        let text = image.section(".text")?;
        let code = Code {
            start: text.address,
            bytes: if text.executable {
                image.contents(memory, text)?
            } else {
                Vec::new()
            },
        };
        Ok(Self {
            window_vtable: window_vtable(image)?,
            id_offsets: find_id_offsets(memory, image, &code)?,
            dna_offset: find_dna_offset(memory, image, &code)?,
            /* These GUI fields are guarded by the virtual table, a readable GUI pointer, a finite
            opacity, and the character's identity in the database before every use. Unknown values
            fail. */
            gui_offset: 0x60,
            opacity_offset: 0x108,
        })
    }

    /// The layout that was saved for the same executable, if all of it is plausible.
    pub fn load(file: &Path, exe_hash: &str, window_vtable: u32) -> Option<Self> {
        let cache: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        let layout = &cache["layout"];
        if cache["format"] != 1
            || cache["exeHash"] != exe_hash
            || layout["format"] != 2
            || layout["windowVtableRva"] != window_vtable
        {
            return None;
        }
        let offset = |value: &Value, range: RangeInclusive<u32>| {
            u32::try_from(value.as_u64()?)
                .ok()
                .filter(|offset| range.contains(offset))
        };
        let ids = layout["idOffsets"].as_array()?;
        let id_offsets: Option<Vec<u32>> = ids.iter().map(|id| offset(id, 0x18..=0x400)).collect();
        let id_offsets = id_offsets?;
        let distinct: BTreeSet<&u32> = id_offsets.iter().collect();
        if !(1..=32).contains(&id_offsets.len()) || distinct.len() != id_offsets.len() {
            return None;
        }
        Some(Self {
            window_vtable,
            id_offsets,
            dna_offset: offset(&layout["dnaOffset"], 0x40..=0x800)?,
            gui_offset: offset(&layout["guiOffset"], 0x18..=0x800)?,
            opacity_offset: offset(&layout["opacityOffset"], 0x18..=0x2000)?,
        })
    }

    pub fn save(&self, file: &Path, exe_hash: &str) -> std::io::Result<()> {
        let cache = json!({
            "format": 1,
            "exeHash": exe_hash,
            "layout": {
                "format": 2,
                "windowVtableRva": self.window_vtable,
                "idOffsets": self.id_offsets,
                "dnaOffset": self.dna_offset,
                "databaseClass": DATABASE,
                "idlerClass": IDLER,
                "guiOffset": self.gui_offset,
                "opacityOffset": self.opacity_offset,
            },
        });
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut temporary = file.as_os_str().to_owned();
        temporary.push(".tmp");
        fs::write(&temporary, format!("{cache:#}"))?;
        fs::rename(&temporary, file).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
    }
}

pub(crate) fn window_vtable(image: &Image) -> Result<u32> {
    Ok((image.vtable(WINDOW)? - image.base) as u32)
}

/// The code section. Positions are signed because a jump can lead out of it, where nothing decodes.
struct Code {
    start: u64,
    bytes: Vec<u8>,
}

impl Code {
    fn position(&self, address: u64) -> Option<i64> {
        address.checked_sub(self.start)?.try_into().ok()
    }

    fn instruction(&self, at: i64) -> Option<(Instruction, i64)> {
        let instruction = decode(self.bytes.get(usize::try_from(at).ok()?..)?)?;
        Some((instruction, at + instruction.size as i64))
    }
}

/// Registers with their width: a value is only followed through moves of its full width.
#[derive(Clone, Copy)]
struct Registers(u64);

impl Registers {
    fn only(register: Register) -> Self {
        Self(Self::bit(register))
    }

    fn bit(register: Register) -> u64 {
        1 << (register.number * 4 + (register.bits / 8).trailing_zeros() as u8)
    }

    fn contains(self, register: Register) -> bool {
        self.0 & Self::bit(register) != 0
    }

    fn insert(&mut self, register: Register) {
        self.0 |= Self::bit(register);
    }

    fn remove(&mut self, register: Register) {
        self.0 &= !Self::bit(register);
    }

    fn remove_volatile(&mut self) {
        for number in VOLATILE {
            self.remove(Register { number, bits: 64 });
        }
    }
}

/// Windows can carry the shown ID in different fields. The code only proposes candidates. Every read
/// must find exactly one that agrees with the character database, and never just take the first.
fn find_id_offsets(memory: &Memory, image: &Image, code: &Code) -> Result<Vec<u32>> {
    let methods = image
        .bytes(memory, image.vtable(WINDOW)?, MAX_METHODS * 8)?
        .unwrap_or_default();
    let mut fields = BTreeSet::new();
    for method in methods.as_chunks().0 {
        let method = u64::from_le_bytes(*method);
        if image.in_section(method, ".text")
            && let Some(start) = code.position(method)
        {
            // Other methods need not keep to the instructions that the decoder knows.
            let _ = collect_compared_fields(code, start, &mut fields);
        }
    }
    if fields.is_empty() {
        return Err(
            "CK3’s shown-character ID offset is not recognized; Live Game Link will not guess it."
                .into(),
        );
    }
    Ok(fields.into_iter().collect())
}

/// Finds the fields that a short method compares in order to return whether they are equal.
fn collect_compared_fields(code: &Code, start: i64, fields: &mut BTreeSet<u32>) -> Option<()> {
    let mut objects = Registers::only(RCX);
    let mut compared = None;
    let mut at = start;
    for _ in 0..MAX_METHOD {
        let (instruction, next) = code.instruction(at)?;
        if let Operand::Register(target) = instruction.operands[0] {
            match (instruction.mnemonic, instruction.operands[1]) {
                (Mnemonic::Mov, Operand::Register(source)) if objects.contains(source) => {
                    objects.insert(target);
                }
                _ => objects.remove(target),
            }
        }
        match instruction.mnemonic {
            Mnemonic::Cmp => compared = Some(instruction.operands),
            Mnemonic::Sete => {
                for operand in compared.take().into_iter().flatten() {
                    if let Operand::Field {
                        base,
                        displacement: field @ 0x18..=0x400,
                    } = operand
                        && objects.contains(base)
                    {
                        fields.insert(field.cast_unsigned());
                    }
                }
            }
            Mnemonic::Ret | Mnemonic::Jmp | Mnemonic::Int3 => break,
            Mnemonic::Test => {}
            mnemonic => {
                compared = None;
                if mnemonic == Mnemonic::Call {
                    objects.remove_volatile();
                }
            }
        }
        at = next;
    }
    Some(())
}

/// Every method that reads a saved character must agree about the field behind the word “dna”.
fn find_dna_offset(memory: &Memory, image: &Image, code: &Code) -> Result<u32> {
    let token = find_keyword_token(memory, image, "dna")?;
    let mut found = None;
    let mut has_vtable = false;
    for vtable in image.vtables(CHARACTER) {
        has_vtable = true;
        let method = image
            .bytes(memory, vtable.address + 32, 8)?
            .and_then(|word| u64_at(&word, 0));
        let start = method
            .filter(|method| image.in_section(*method, ".text"))
            .and_then(|method| code.position(method));
        let Some(field) = start.and_then(|start| find_token_field(code, start, token)) else {
            continue;
        };
        let offset = vtable.offset.saturating_add(field);
        if !(0x40..=0x800).contains(&offset) || found.is_some_and(|other| other != offset) {
            return Err("CK3’s character save fields disagree about the DNA location.".into());
        }
        found = Some(offset);
    }
    if !has_vtable {
        return Err("CK3’s character class was not found.".into());
    }
    let offset = found
        .ok_or("CK3’s DNA field could not be safely derived from its save-field dispatcher.")?;
    Ok(offset.cast_unsigned())
}

/// CK3 numbers the words of its save format in a long table of numbers and names.
fn find_keyword_token(memory: &Memory, image: &Image, keyword: &str) -> Result<u32> {
    const ENTRY: usize = 16;
    const MAX_ENTRIES: usize = 0x20_0000 / ENTRY;
    let rdata = image.section(".rdata")?;
    let bytes = image.contents(memory, rdata)?;
    let entry = |at: usize| {
        let (token, name) = (u64_at(&bytes, at)?, u64_at(&bytes, at + 8)?);
        (token < 0x10_0000 && image.in_section(name, ".rdata")).then_some(token as u32)
    };
    let mut tokens = BTreeSet::new();
    for name in find_all(&bytes, format!("\0{keyword}\0").as_bytes()) {
        memory.stop.check()?;
        let pointer = (rdata.address + name as u64 + 1).to_le_bytes();
        for at in find_all(&bytes, &pointer).filter_map(|name| name.checked_sub(8)) {
            let Some(token) = entry(at) else { continue };
            memory.stop.check()?;
            // A pair that only looks like an entry has no neighbors.
            let is_entry = |at: &usize| entry(*at).is_some();
            let before = (1..MAX_ENTRIES).map_while(|count| at.checked_sub(count * ENTRY));
            let after = (1..MAX_ENTRIES).map(|count| at + count * ENTRY);
            let neighbors =
                before.take_while(is_entry).count() + after.take_while(is_entry).count();
            if neighbors + 1 >= 1000 {
                tokens.insert(token);
            }
        }
    }
    match tokens.first() {
        Some(token) if tokens.len() == 1 => Ok(*token),
        _ => {
            let problem = "save token could not be uniquely resolved.";
            Err(format!("CK3’s “{keyword}” {problem}").into())
        }
    }
}

/// The only field that the method starting at `start` selects for `token`.
fn find_token_field(code: &Code, start: i64, token: u32) -> Option<i32> {
    let start = skip_adjustment(code, start)?;
    let register = find_token_register(code, start)?;
    let fields = collect_token_fields(code, start, register, token)?;
    fields.first().copied().filter(|_| fields.len() == 1)
}

/// Methods of further base classes can start with a jump that corrects the object's address.
fn skip_adjustment(code: &Code, start: i64) -> Option<i64> {
    let (first, next) = code.instruction(start)?;
    let (second, next) = code.instruction(next)?;
    let (third, next) = code.instruction(next)?;
    match [first.mnemonic, second.mnemonic, third.mnemonic] {
        [Mnemonic::Movsxd, Mnemonic::Sub, Mnemonic::Jmp] => Some(next + i64::from(third.branch?)),
        _ => Some(start),
    }
}

/// The token is the first 32-bit value that the method compares with a constant.
fn find_token_register(code: &Code, start: i64) -> Option<Register> {
    let mut at = start;
    for _ in 0..MAX_METHOD {
        let (instruction, next) = code.instruction(at)?;
        match (instruction.mnemonic, instruction.operands) {
            (
                Mnemonic::Cmp | Mnemonic::Sub,
                [
                    Operand::Register(register @ Register { bits: 32, .. }),
                    Operand::Immediate(_),
                ],
            ) => return Some(register),
            (Mnemonic::Ret, _) => return None,
            _ => at = next,
        }
    }
    None
}

/// A way through a dispatcher, which compares the token with one constant after the other.
#[derive(Clone, Copy)]
struct Way {
    at: i64,
    /// What was subtracted from the token so far.
    subtracted: u32,
    /// The token for which this way is taken, once a comparison has decided it.
    token: Option<u32>,
    /// The token that the last comparison asked for.
    compared: Option<u32>,
    tokens: Registers,
    objects: Registers,
}

/// Follows all ways through a dispatcher and collects the fields whose address it takes for `token`.
/// `None` if any of them leads to something that the decoder does not know.
fn collect_token_fields(
    code: &Code,
    start: i64,
    register: Register,
    token: u32,
) -> Option<BTreeSet<i32>> {
    let mut fields = BTreeSet::new();
    let mut seen = HashSet::new();
    let mut open = vec![Way {
        at: start,
        subtracted: 0,
        token: None,
        compared: None,
        tokens: Registers::only(register),
        objects: Registers::only(RCX),
    }];
    while let Some(mut way) = open.pop() {
        while seen.len() < MAX_DISPATCHER && seen.insert((way.at, way.subtracted, way.token)) {
            let (instruction, next) = code.instruction(way.at)?;
            let [target, source] = instruction.operands;
            let mnemonic = instruction.mnemonic;
            match (mnemonic, target, source) {
                (
                    Mnemonic::Cmp | Mnemonic::Sub | Mnemonic::Add,
                    Operand::Register(target),
                    Operand::Immediate(value),
                ) if way.tokens.contains(target) => {
                    let value = value as u32;
                    let asked = match mnemonic {
                        Mnemonic::Add => way.subtracted.wrapping_sub(value),
                        _ => way.subtracted.wrapping_add(value),
                    };
                    if mnemonic != Mnemonic::Cmp {
                        way.subtracted = asked;
                    }
                    way.compared = Some(asked);
                }
                (Mnemonic::Dec, Operand::Register(target), _) if way.tokens.contains(target) => {
                    way.subtracted = way.subtracted.wrapping_add(1);
                    way.compared = Some(way.subtracted);
                }
                (Mnemonic::Cmp | Mnemonic::Test, ..) => way.compared = None,
                _ => {}
            }
            if let Operand::Register(target) = target {
                match (mnemonic, source) {
                    (Mnemonic::Mov, Operand::Register(source)) if way.tokens.contains(source) => {
                        way.tokens.insert(target);
                    }
                    (Mnemonic::Mov, Operand::Register(source)) if way.objects.contains(source) => {
                        way.objects.insert(target);
                    }
                    (
                        Mnemonic::Mov
                        | Mnemonic::Lea
                        | Mnemonic::Xor
                        | Mnemonic::Movzx
                        | Mnemonic::Movsx
                        | Mnemonic::Movsxd
                        | Mnemonic::Pop,
                        _,
                    ) => {
                        way.tokens.remove(target);
                        way.objects.remove(target);
                    }
                    _ => {}
                }
            }
            let branch = instruction
                .branch
                .map(|distance| next + i64::from(distance));
            let near = branch.filter(|target| (target - start).abs() < MAX_JUMP);
            match mnemonic {
                // The stack probe, which a subtraction follows, keeps these registers.
                Mnemonic::Call if code.instruction(next)?.0.mnemonic != Mnemonic::Sub => {
                    way.objects.remove_volatile();
                }
                Mnemonic::Jmp => {
                    let Some(target) = near else { break };
                    way.at = target;
                    continue;
                }
                Mnemonic::Je | Mnemonic::Jne | Mnemonic::JumpIf => {
                    let mut taken = way;
                    way.at = next;
                    if mnemonic == Mnemonic::Jne {
                        way.token = way.compared.or(way.token);
                    }
                    if let Some(target) = near {
                        open.push(way);
                        taken.at = target;
                        if mnemonic == Mnemonic::Je {
                            taken.token = taken.compared.or(taken.token);
                        }
                        taken.compared = None;
                        way = taken;
                    }
                    continue;
                }
                Mnemonic::Lea => {
                    if let (Some(selected), Operand::Field { base, displacement }) =
                        (way.token, source)
                        && way.objects.contains(base)
                    {
                        if selected == token {
                            fields.insert(displacement);
                        }
                        break;
                    }
                }
                Mnemonic::Ret | Mnemonic::Int3 => break,
                _ => {}
            }
            way.at = next;
        }
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{DNA_KEYWORD, RUNNING, Simulation, TEXT, TestFolder};

    const R8D: Register = Register {
        number: 8,
        bits: 32,
    };

    fn find(simulation: &Simulation) -> Result<Layout> {
        let file = fs::read(&simulation.game.executable).unwrap();
        let process = simulation.process();
        let memory = Memory::new(&process, &RUNNING);
        Layout::find(&memory, &Image::load(&memory, &file)?)
    }

    #[test]
    fn derives_the_fields_from_the_code() {
        let expected = Layout {
            window_vtable: 0x2100,
            id_offsets: vec![0xc8, 0xf8],
            dna_offset: 0x160,
            gui_offset: 0x60,
            opacity_offset: 0x108,
        };
        assert_eq!(find(&Simulation::new()), Ok(expected));
    }

    #[test]
    fn refuses_a_build_that_it_does_not_understand() {
        let change = |address: u64, bytes: &[u8]| {
            let simulation = Simulation::new();
            simulation.state().put(address, bytes);
            find(&simulation).unwrap_err().to_string()
        };
        // No method compares the shown ID.
        let simulation = Simulation::new();
        simulation.state().put(TEXT + 0x100, &[0xc3]);
        simulation.state().put(TEXT + 0x120, &[0xc3]);
        assert!(
            find(&simulation)
                .unwrap_err()
                .to_string()
                .contains("will not guess it")
        );
        // The dispatcher does not know the token of the word.
        assert!(change(DNA_KEYWORD, &[0x01]).contains("could not be safely derived"));
        // The table of words is too short to be one.
        assert!(change(DNA_KEYWORD + 500 * 16, &[0xff; 8]).contains("save token"));
        // An unknown instruction could change everything after it.
        assert!(change(TEXT + 0x209, &[0x0f, 0x0b]).contains("could not be safely derived"));
        // The field lies outside of what a character can have.
        assert!(change(TEXT + 0x210, &[0x08, 0x10]).contains("disagree"));
    }

    fn token_fields(code: &[u8], token: u32) -> Option<Vec<i32>> {
        let code = Code {
            start: 0,
            bytes: code.to_vec(),
        };
        Some(
            collect_token_fields(&code, 0, R8D, token)?
                .into_iter()
                .collect(),
        )
    }

    #[test]
    fn follows_every_way_through_a_dispatcher() {
        let mut code = vec![
            0x41, 0x83, 0xe8, 0x10, // 00: sub r8d, 10h
            0x74, 0x14, // 04: je 1a
            0x41, 0x83, 0xe8, 0x01, // 06: sub r8d, 1
            0x75, 0x05, // 0a: jne 11
            0x48, 0x8d, 0x41, 0x40, 0xc3, // 0c: lea rax, [rcx+40h]; ret
            0x41, 0x83, 0xf8, 0x05, // 11: cmp r8d, 5
            0x74, 0x08, // 15: je 1f
            0x32, 0xc0, 0xc3, // 17: xor al, al; ret
            0x48, 0x8d, 0x41, 0x20, 0xc3, // 1a: lea rax, [rcx+20h]; ret
            0x48, 0x8d, 0x41, 0x60, 0xc3, // 1f: lea rax, [rcx+60h]; ret
        ];
        for (token, field) in [(0x10, 0x20), (0x11, 0x40), (0x16, 0x60)] {
            assert_eq!(token_fields(&code, token), Some(vec![field]), "{token:x}");
        }
        assert_eq!(token_fields(&code, 0x12), Some(Vec::new()));

        code[0x17..0x19].copy_from_slice(&[0x0f, 0x0b]);
        assert_eq!(token_fields(&code, 0x10), None, "one way is unknown");
    }

    #[test]
    fn counts_every_step_of_the_token() {
        let code = [
            0x41, 0x83, 0xe8, 0x10, // 00: sub r8d, 10h
            0x74, 0x0b, // 04: je 11
            0x41, 0xff, 0xc8, // 06: dec r8d
            0x74, 0x07, // 09: je 12
            0x41, 0x83, 0xc0, 0x03, // 0b: add r8d, 3
            0x74, 0x06, // 0f: je 17
            0xc3, // 11: ret
            0x48, 0x8d, 0x41, 0x20, 0xc3, // 12: lea rax, [rcx+20h]; ret
            0x48, 0x8d, 0x41, 0x40, 0xc3, // 17: lea rax, [rcx+40h]; ret
        ];
        for (token, fields) in [(0x10, vec![]), (0x11, vec![0x20]), (0x0e, vec![0x40])] {
            assert_eq!(token_fields(&code, token), Some(fields), "{token:x}");
        }
    }

    #[test]
    fn a_token_with_two_fields_is_not_decided() {
        let code = [
            0x41, 0x83, 0xe8, 0x10, // 00: sub r8d, 10h
            0x75, 0x0e, // 04: jne 14
            0x84, 0xd2, // 06: test dl, dl
            0x74, 0x05, // 08: je 0f
            0x48, 0x8d, 0x41, 0x40, 0xc3, // 0a: lea rax, [rcx+40h]; ret
            0x48, 0x8d, 0x41, 0x20, 0xc3, // 0f: lea rax, [rcx+20h]; ret
            0xc3, // 14: ret
        ];
        assert_eq!(token_fields(&code, 0x10), Some(vec![0x20, 0x40]));
        assert_eq!(
            find_token_field(
                &Code {
                    start: 0,
                    bytes: code.to_vec()
                },
                0,
                0x10
            ),
            None
        );
    }

    #[test]
    fn a_call_can_change_the_register_of_the_object() {
        let code = [
            0x48, 0x89, 0xcb, // 00: mov rbx, rcx
            0xe8, 0, 0, 0, 0,    // 03: call
            0x90, // 08: nop
            0x41, 0x83, 0xe8, 0x10, // 09: sub r8d, 10h
            0x75, 0x09, // 0d: jne 18
            0x48, 0x8d, 0x41, 0x40, // 0f: lea rax, [rcx+40h]
            0x48, 0x8d, 0x43, 0x20, 0xc3, // 13: lea rax, [rbx+20h]; ret
            0xc3, // 18: ret
        ];
        assert_eq!(token_fields(&code, 0x10), Some(vec![0x20]));
    }

    /// The format must not change, so that an existing file stays valid.
    const SAVED: &str = r#"{
  "format": 1,
  "exeHash": "abc",
  "layout": {
    "format": 2,
    "windowVtableRva": 8448,
    "idOffsets": [
      200,
      248
    ],
    "dnaOffset": 352,
    "databaseClass": ".?AV?$TPdxRefDatabase@VCCharacter@@$07@@",
    "idlerClass": ".?AVCInGameInterfaceIdler@@",
    "guiOffset": 96,
    "opacityOffset": 264
  }
}"#;

    #[test]
    fn keeps_the_format_of_the_cache() {
        let folder = TestFolder::new();
        folder.write("saved.json", SAVED);
        let layout = Layout::load(&folder.path("saved.json"), "abc", 0x2100).unwrap();
        assert_eq!(
            (layout.id_offsets.as_slice(), layout.dna_offset),
            (&[200, 248][..], 352)
        );
        let copy = folder.path("new/copy.json");
        layout.save(&copy, "abc").unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), SAVED);
        assert!(!folder.path("new/copy.json.tmp").exists());
    }

    #[test]
    fn ignores_a_cache_that_is_not_certain() {
        let folder = TestFolder::new();
        let file = folder.path("saved.json");
        let load = |text: String| {
            folder.write("saved.json", text);
            Layout::load(&file, "abc", 0x2100)
        };
        assert!(load(SAVED.to_owned()).is_some());
        assert!(
            Layout::load(&file, "abd", 0x2100).is_none(),
            "another build"
        );
        assert!(
            Layout::load(&file, "abc", 0x2108).is_none(),
            "another place of the class"
        );
        assert!(Layout::load(&folder.path("none.json"), "abc", 0x2100).is_none());
        for (old, new) in [
            ("\"format\": 1", "\"format\": 2"),
            ("\"format\": 2", "\"format\": 1"),
            ("200,", "248,"),
            ("200,", "16,"),
            ("200,", "1025,"),
            ("200,", "200.5,"),
            ("200,\n      248", ""),
            ("352", "2049"),
            ("352", "-352"),
            ("96", "null"),
            ("264", "8193"),
            ("}", ""),
        ] {
            assert!(
                load(SAVED.replacen(old, new, 1)).is_none(),
                "{old} -> {new}"
            );
        }
    }
}
