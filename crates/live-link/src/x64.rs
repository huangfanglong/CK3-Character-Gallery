//! A deliberately small, fail-closed x86-64 decoder for compiler-generated field dispatchers.
//!
//! It is not a general disassembler. Whatever it does not know it refuses, because after a guessed
//! instruction size every following instruction would be a guess too.

const MAX_SIZE: usize = 15;

/// The bits of a REX prefix.
const WIDE: u8 = 8;
const EXTEND_REGISTER: u8 = 4;
const EXTEND_INDEX: u8 = 2;
const EXTEND_BASE: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mnemonic {
    Add,
    Call,
    Cmp,
    Dec,
    Int3,
    Je,
    Jmp,
    Jne,
    /// A jump with any other condition.
    JumpIf,
    Lea,
    Mov,
    Movsx,
    Movsxd,
    Movzx,
    Pop,
    Ret,
    Sete,
    Sub,
    Test,
    Xor,
    /// Known, but only its size and operands matter.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Register {
    pub number: u8,
    pub bits: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operand {
    Register(Register),
    /// Memory at a constant distance from a register, which is how code reaches the fields of an
    /// object.
    Field {
        base: Register,
        displacement: i32,
    },
    Immediate(i64),
    /// No operand, a vector register, or memory that is addressed in another way.
    Other,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Instruction {
    pub mnemonic: Mnemonic,
    pub operands: [Operand; 2],
    /// Where a direct jump or call leads, counted from the next instruction.
    pub branch: Option<i32>,
    pub size: usize,
}

/// Decodes the first instruction of `code`. `None` if it is cut off or not supported.
pub(crate) fn decode(code: &[u8]) -> Option<Instruction> {
    let code = &code[..code.len().min(MAX_SIZE)];
    let mut decoder = Decoder {
        code,
        at: 0,
        rex: 0,
        prefix: 0,
    };
    let (mnemonic, operands, branch) = decoder.instruction()?;
    Some(Instruction {
        mnemonic,
        operands,
        branch,
        size: decoder.at,
    })
}

type Decoded = (Mnemonic, [Operand; 2], Option<i32>);

struct Decoder<'a> {
    code: &'a [u8],
    at: usize,
    rex: u8,
    prefix: u8,
}

struct ModRm {
    /// The register field, which some opcodes use to select the operation.
    extension: u8,
    register: Operand,
    operand: Operand,
}

impl Decoder<'_> {
    fn instruction(&mut self) -> Option<Decoded> {
        use Mnemonic::*;
        loop {
            match *self.code.get(self.at)? {
                prefix @ (0x66 | 0xf2 | 0xf3) => self.prefix = prefix,
                rex @ 0x40..=0x4f => self.rex = rex,
                _ => break,
            }
            self.at += 1;
        }
        let width = if self.prefix == 0x66 {
            16
        } else if self.rex & WIDE != 0 {
            64
        } else {
            32
        };
        let opcode = self.byte()?;
        let (mnemonic, operands) = match opcode {
            // Two bits of these opcodes tell the width and which operand comes first.
            0x01
            | 0x03
            | 0x08..=0x0b
            | 0x20..=0x23
            | 0x28..=0x2b
            | 0x30..=0x33
            | 0x38..=0x3b
            | 0x84
            | 0x85
            | 0x88..=0x8b => {
                let ModRm {
                    register, operand, ..
                } = self.modrm(if opcode & 1 == 0 { 8 } else { width })?;
                let mnemonic = match opcode {
                    0x84 | 0x85 => Test,
                    0x88..=0x8b => Mov,
                    _ => arithmetic(opcode >> 3),
                };
                (
                    mnemonic,
                    if opcode & 2 == 0 {
                        [operand, register]
                    } else {
                        [register, operand]
                    },
                )
            }
            0x87 => {
                let ModRm {
                    register, operand, ..
                } = self.modrm(width)?;
                (Other, [operand, register])
            }
            0x63 | 0x8d => {
                let ModRm {
                    register, operand, ..
                } = self.modrm(64)?;
                (
                    if opcode == 0x63 { Movsxd } else { Lea },
                    [register, operand],
                )
            }
            0x80 | 0x81 | 0x83 => {
                let modrm = self.modrm(if opcode == 0x80 { 8 } else { width })?;
                let immediate = match opcode {
                    0x80 => self.immediate(8)?,
                    0x81 => self.immediate(width)?,
                    _ => Operand::Immediate(self.signed8()?.into()),
                };
                (arithmetic(modrm.extension), [modrm.operand, immediate])
            }
            0xf6 | 0xf7 => {
                let width = if opcode == 0xf6 { 8 } else { width };
                let modrm = self.modrm(width)?;
                match modrm.extension {
                    0 => (Test, [modrm.operand, self.immediate(width)?]),
                    1 => return None,
                    _ => (Other, [modrm.operand, Operand::Other]),
                }
            }
            0xfe | 0xff => {
                let extension = *self.code.get(self.at)? >> 3 & 7;
                let bits = match (opcode, extension) {
                    (0xfe, _) => 8,
                    (_, 0 | 1) => width,
                    _ => 64,
                };
                let modrm = self.modrm(bits)?;
                let mnemonic = match (extension, opcode) {
                    (0, _) => Other,
                    (1, _) => Dec,
                    (2, 0xff) => Call,
                    (4, 0xff) => Jmp,
                    (3 | 5 | 6, 0xff) => Other,
                    _ => return None,
                };
                (mnemonic, [modrm.operand, Operand::Other])
            }
            0xc6 | 0xc7 => {
                let width = if opcode == 0xc6 { 8 } else { width };
                let modrm = self.modrm(width)?;
                if modrm.extension != 0 {
                    return None;
                }
                (Mov, [modrm.operand, self.immediate(width)?])
            }
            0x50..=0x5f => {
                let register = self.register(opcode & 7, EXTEND_BASE, 64);
                (
                    if opcode < 0x58 { Other } else { Pop },
                    [register, Operand::Other],
                )
            }
            0xb0..=0xbf => {
                let width = if opcode < 0xb8 { 8 } else { width };
                let register = self.register(opcode & 7, EXTEND_BASE, width);
                let immediate = match width {
                    64 => Operand::Immediate(i64::from_le_bytes(self.take()?)),
                    _ => self.immediate(width)?,
                };
                (Mov, [register, immediate])
            }
            0x70..=0x7f => {
                let distance = self.signed8()?;
                return Some(branch(jump(opcode & 15), distance.into()));
            }
            0xe8 => return Some(branch(Call, self.signed32()?)),
            0xe9 => return Some(branch(Jmp, self.signed32()?)),
            0xeb => return Some(branch(Jmp, self.signed8()?.into())),
            0x05 | 0x0d | 0x25 | 0x2d | 0x35 | 0x3d => (
                arithmetic(opcode >> 3),
                [accumulator(width), self.immediate(width)?],
            ),
            0x3c => (Cmp, [accumulator(8), self.immediate(8)?]),
            0xa8 => (Test, [accumulator(8), self.immediate(8)?]),
            0xa9 => (Test, [accumulator(width), self.immediate(width)?]),
            0x68 => (Other, [self.immediate(width)?, Operand::Other]),
            0x6a => (Other, [self.immediate(8)?, Operand::Other]),
            0xc2 => {
                self.take::<2>()?;
                (Ret, [Operand::Other; 2])
            }
            0xc3 => (Ret, [Operand::Other; 2]),
            0xcc => (Int3, [Operand::Other; 2]),
            // nop, pushfq, popfq, leave
            0x90 | 0x9c | 0x9d | 0xc9 => (Other, [Operand::Other; 2]),
            0x0f => return self.extended_instruction(width),
            _ => return None,
        };
        Some((mnemonic, operands, None))
    }

    /// The instructions behind the opcode byte 0f.
    fn extended_instruction(&mut self, width: u8) -> Option<Decoded> {
        use Mnemonic::*;
        let opcode = self.byte()?;
        let (mnemonic, operands) = match opcode {
            0x80..=0x8f => return Some(branch(jump(opcode & 15), self.signed32()?)),
            0x90..=0x9f => {
                let mnemonic = if opcode == 0x94 { Sete } else { Other };
                (mnemonic, [self.modrm(8)?.operand, Operand::Other])
            }
            0xb6 | 0xb7 | 0xbe | 0xbf => {
                let modrm = self.modrm(if opcode & 1 == 0 { 8 } else { 16 })?;
                let register = self.register(modrm.extension, EXTEND_REGISTER, width);
                (
                    if opcode < 0xb8 { Movzx } else { Movsx },
                    [register, modrm.operand],
                )
            }
            0x10 | 0x28 | 0x57 | 0x6f => (Other, [Operand::Other, self.modrm(64)?.operand]),
            0x11 | 0x2f | 0x7f => (Other, [self.modrm(64)?.operand, Operand::Other]),
            0x1e if self.prefix == 0xf3 && self.code.get(self.at) == Some(&0xfa) => {
                self.at += 1; // endbr64
                (Other, [Operand::Other; 2])
            }
            0xaf => {
                let modrm = self.modrm(width)?;
                (Other, [modrm.register, modrm.operand])
            }
            0x1e | 0x1f | 0xae => (Other, [self.modrm(width)?.operand, Operand::Other]),
            _ => return None,
        };
        Some((mnemonic, operands, None))
    }

    fn modrm(&mut self, bits: u8) -> Option<ModRm> {
        let byte = self.byte()?;
        let (mode, extension, low) = (byte >> 6, byte >> 3 & 7, byte & 7);
        let operand = if mode == 3 {
            self.register(low, EXTEND_BASE, bits)
        } else {
            let mut base = low;
            let mut indexed = false;
            if low == 4 {
                let sib = self.byte()?;
                base = sib & 7;
                indexed = sib >> 3 & 7 != 4 || self.rex & EXTEND_INDEX != 0;
            }
            // Without a base register the address is absolute or relative to the instruction.
            let absolute = base == 5 && mode == 0;
            let displacement = match mode {
                0 if !absolute => 0,
                1 => self.signed8()?.into(),
                _ => self.signed32()?,
            };
            match self.register(base, EXTEND_BASE, 64) {
                Operand::Register(base) if !absolute && !indexed => {
                    Operand::Field { base, displacement }
                }
                _ => Operand::Other,
            }
        };
        Some(ModRm {
            extension,
            register: self.register(extension, EXTEND_REGISTER, bits),
            operand,
        })
    }

    /// `extension` is the bit of the REX prefix that selects the upper eight registers.
    fn register(&self, number: u8, extension: u8, bits: u8) -> Operand {
        let number = if self.rex & extension == 0 {
            number
        } else {
            number + 8
        };
        Operand::Register(Register { number, bits })
    }

    /// An unsigned constant for an operand of `bits`. 64-bit operands still use a 32-bit constant.
    fn immediate(&mut self, bits: u8) -> Option<Operand> {
        Some(Operand::Immediate(match bits {
            8 => self.byte()?.into(),
            16 => u16::from_le_bytes(self.take()?).into(),
            _ => u32::from_le_bytes(self.take()?).into(),
        }))
    }

    fn signed8(&mut self) -> Option<i8> {
        self.byte().map(u8::cast_signed)
    }

    fn signed32(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take().map(|[byte]| byte)
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = *self.code.get(self.at..)?.first_chunk()?;
        self.at += N;
        Some(bytes)
    }
}

fn accumulator(bits: u8) -> Operand {
    Operand::Register(Register { number: 0, bits })
}

fn arithmetic(operation: u8) -> Mnemonic {
    match operation {
        0 => Mnemonic::Add,
        5 => Mnemonic::Sub,
        6 => Mnemonic::Xor,
        7 => Mnemonic::Cmp,
        _ => Mnemonic::Other,
    }
}

fn jump(condition: u8) -> Mnemonic {
    match condition {
        4 => Mnemonic::Je,
        5 => Mnemonic::Jne,
        _ => Mnemonic::JumpIf,
    }
}

fn branch(mnemonic: Mnemonic, distance: i32) -> Decoded {
    (mnemonic, [Operand::Other; 2], Some(distance))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAX: Operand = Operand::Register(Register {
        number: 0,
        bits: 32,
    });
    const AL: Operand = Operand::Register(Register { number: 0, bits: 8 });

    fn register(number: u8, bits: u8) -> Operand {
        Operand::Register(Register { number, bits })
    }

    fn field(number: u8, displacement: i32) -> Operand {
        Operand::Field {
            base: Register { number, bits: 64 },
            displacement,
        }
    }

    #[test]
    fn decodes_the_instructions_of_field_dispatchers() {
        let cases: [(&[u8], Mnemonic, [Operand; 2]); 13] = [
            (
                &[0x41, 0x8b, 0x40, 0x18],
                Mnemonic::Mov,
                [EAX, field(8, 0x18)],
            ),
            (
                &[0x81, 0xe9, 0x78, 0x56, 0x34, 0x12],
                Mnemonic::Sub,
                [register(1, 32), Operand::Immediate(0x1234_5678)],
            ),
            (
                &[0x83, 0xe9, 0xff],
                Mnemonic::Sub,
                [register(1, 32), Operand::Immediate(-1)],
            ),
            (
                &[0x48, 0x8d, 0x81, 0x60, 1, 0, 0],
                Mnemonic::Lea,
                [register(0, 64), field(1, 0x160)],
            ),
            (
                &[0x48, 0x39, 0x93, 0xf8, 0, 0, 0],
                Mnemonic::Cmp,
                [field(3, 0xf8), register(2, 64)],
            ),
            (
                &[0x48, 0x89, 0xcb],
                Mnemonic::Mov,
                [register(3, 64), register(1, 64)],
            ),
            (
                &[0x41, 0xff, 0xc8],
                Mnemonic::Dec,
                [register(8, 32), Operand::Other],
            ),
            (
                &[0xff, 0xd0],
                Mnemonic::Call,
                [register(0, 64), Operand::Other],
            ),
            (&[0x32, 0xc0], Mnemonic::Xor, [AL, AL]),
            (&[0x38, 0xd8], Mnemonic::Cmp, [AL, register(3, 8)]),
            (&[0x3c, 0x12], Mnemonic::Cmp, [AL, Operand::Immediate(0x12)]),
            (
                &[0xa8, 0x12],
                Mnemonic::Test,
                [AL, Operand::Immediate(0x12)],
            ),
            (&[0x0f, 0x94, 0xc0], Mnemonic::Sete, [AL, Operand::Other]),
        ];
        for (code, mnemonic, operands) in cases {
            let instruction = decode(code).unwrap();
            assert_eq!(
                (instruction.mnemonic, instruction.operands),
                (mnemonic, operands)
            );
            assert_eq!(instruction.size, code.len(), "{code:02x?}");
        }
    }

    #[test]
    fn counts_branches_from_the_next_instruction() {
        let near = decode(&[0x0f, 0x84, 0x10, 0, 0, 0]).unwrap();
        assert_eq!(
            (near.mnemonic, near.branch, near.size),
            (Mnemonic::Je, Some(0x10), 6)
        );
        let back = decode(&[0xeb, 0xfe]).unwrap();
        assert_eq!(
            (back.mnemonic, back.branch, back.size),
            (Mnemonic::Jmp, Some(-2), 2)
        );
        let through_register = decode(&[0xff, 0xe0]).unwrap();
        assert_eq!(
            (through_register.mnemonic, through_register.branch),
            (Mnemonic::Jmp, None)
        );
    }

    #[test]
    fn addresses_without_a_plain_base_are_no_fields() {
        let cases: [&[u8]; 3] = [
            &[0x48, 0x8d, 0x05, 0x60, 1, 0, 0],       // lea rax, [rip+160h]
            &[0x48, 0x8d, 0x04, 0x25, 0x60, 1, 0, 0], // lea rax, [160h]
            &[0x48, 0x8d, 0x44, 0x91, 0x60],          // lea rax, [rcx+rdx*4+60h]
        ];
        for code in cases {
            let instruction = decode(code).unwrap();
            assert_eq!(instruction.operands[1], Operand::Other);
            assert_eq!(instruction.size, code.len());
        }
        let through_sib = decode(&[0x48, 0x8d, 0x44, 0x24, 0x60]).unwrap();
        assert_eq!(
            through_sib.operands[1],
            field(4, 0x60),
            "rsp needs the longer form"
        );
    }

    #[test]
    fn knows_the_size_of_every_constant() {
        let sixteen_bits: [&[u8]; 6] = [
            &[0x66, 0x81, 0xc0, 0x34, 0x12],
            &[0x66, 0xf7, 0xc0, 0x34, 0x12],
            &[0x66, 0xc7, 0xc0, 0x34, 0x12],
            &[0x66, 0x05, 0x34, 0x12],
            &[0x66, 0xa9, 0x34, 0x12],
            &[0x66, 0x68, 0x34, 0x12],
        ];
        for code in sixteen_bits {
            let instruction = decode(&[code, &[0xcc]].concat()).unwrap();
            assert_eq!(instruction.size, code.len(), "{code:02x?}");
            assert!(instruction.operands.contains(&Operand::Immediate(0x1234)));
        }
        assert_eq!(
            decode(sixteen_bits[4]).unwrap().operands[0],
            register(0, 16)
        );
        assert_eq!(
            decode(&[0xc7, 0xc0, 0x78, 0x56, 0x34, 0x12]).unwrap().size,
            6
        );
        assert_eq!(
            decode(&[0x48, 0xc7, 0xc0, 0x78, 0x56, 0x34, 0x12])
                .unwrap()
                .size,
            7
        );
        assert_eq!(
            decode(&[0x48, 0xb8, 1, 2, 3, 4, 5, 6, 7, 8]).unwrap().size,
            10
        );
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        let cases: [&[u8]; 7] = [
            &[],
            &[0x62],                   // another instruction set
            &[0x0f, 0x44, 0xc1],       // cmove
            &[0xc7, 0xc8, 0, 0, 0, 0], // no such mov
            &[0x81, 0xe9, 0x78, 0x56], // cut off
            &[0x8b],                   // cut off
            &[0x66; 20],               // longer than an instruction can be
        ];
        for code in cases {
            assert!(decode(code).is_none(), "{code:02x?}");
        }
    }
}
