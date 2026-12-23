//! Reads the DNA of the character that is open in a running Crusader Kings III, and changes it on
//! request.
//!
//! Everything goes through [`LiveLink`]. It never injects code and never changes a file of the game.
//! It finds what it needs through the type information and the code of the running build, and it
//! refuses to work whenever that leaves any doubt.

mod catalog;
pub mod dna;
mod engine;
mod error;
mod genes;
mod image;
mod layout;
mod link;
mod process;
mod session;
#[cfg(test)]
mod simulation;
mod windows;
mod x64;

pub use link::LiveLink;

/// A running CK3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub pid: u32,
    /// The full path of its `ck3.exe`.
    pub executable: String,
}

/// The character whose window is open in CK3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: u32,
    /// The name as CK3 stores it, which can be the key of a translation.
    pub name: String,
}

/// The DNA that was read from the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// Persistent DNA, as CK3's ruler designer reads it. It has no hair, beard or clothes.
    pub dna: String,
    pub target: Target,
    pub gene_count: usize,
}

/// A change of DNA that was written and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub target: Target,
    /// Until when it can be undone, in milliseconds since 1970.
    pub undo_until: i64,
}
