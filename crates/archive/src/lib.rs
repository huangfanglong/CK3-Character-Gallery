//! The gallery's archive on disk: collections, characters and their portraits, import and
//! export, and the settings kept next to them.
//!
//! Every function blocks until it is done. An error is the message for the user. Two calls that
//! save the same file must not overlap.

mod animation;
mod crop;
mod dna;
mod files;
mod model;
mod old_profile;
mod palette;
mod portraits;
mod rules;
mod settings;
mod store;
mod time;
mod transfer;

pub use animation::{GifInfo, crop_gif, inspect_gif, read_gif};
pub use crop::{Crop, PORTRAIT_SIZE, crop_still};
pub use dna::{homogenize_dna, is_valid_dna};
pub use model::{Character, Collection, SortMode, new_id, parse_color};
pub use portraits::{copy_portrait, delete_image, resolve_image, save_loop, save_portrait};
pub use rules::{
    MAX_NAME_LENGTH, MAX_PORTRAITS, automatic_character_name, note_tag_ranges, note_tags, shorten,
    text_length, unique_collection_name,
};
pub use settings::{
    CaptureFrame, CaptureFrames, DockPosition, DockPreferences, LiveLink, Settings,
};
pub use store::{Opened, Saved, open, save};
pub use time::now;
pub use transfer::{
    ExportInfo, duplicate_character, duplicate_collection, export_collection, export_folder,
    import_collection, is_export, read_export,
};
