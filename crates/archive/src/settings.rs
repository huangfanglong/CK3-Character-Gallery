//! The settings files next to the archive.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::files::{Replacement, file_error, parse_json, read_existing};
use crate::old_profile::read_local_storage;
use crate::rules::{MAX_NAME_LENGTH, shorten, trim};

const GALLERY_FILE: &str = "gallery-settings.json";
const DOCK_FILE: &str = "ui-settings.json";

const DEFAULT_LOOP_SEARCH_SECONDS: u32 = 2;
const MAX_LOOP_SEARCH_SECONDS: u32 = 25;

/// The settings of the gallery, in `gallery-settings.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The IDs of the favorite characters, in the order in which they were added.
    pub favorites: Vec<String>,
    /// Whether animated portraits only play while the pointer is on them.
    pub living_contact: bool,
    /// The last frame for captures, for every size of the game's own picture.
    pub capture_frames: CaptureFrames,
    /// The frames of version 4, which belong to a picture of the whole window with its title bar.
    pub whole_window_frames: CaptureFrames,
    /// How long a recording may continue to find a smooth loop, from 1 to 25.
    pub loop_search_seconds: u32,
}

/// Keyed by the width and height of the picture they belong to.
pub type CaptureFrames = BTreeMap<(u32, u32), CaptureFrame>;

/// A square in a picture. The center is relative to its width and height, the size to the shorter
/// of the two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureFrame {
    pub center_x: f64,
    pub center_y: f64,
    pub size: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            favorites: Vec::new(),
            living_contact: false,
            capture_frames: BTreeMap::new(),
            whole_window_frames: BTreeMap::new(),
            loop_search_seconds: DEFAULT_LOOP_SEARCH_SECONDS,
        }
    }
}

impl Settings {
    /// Reads the settings. As long as there is no usable file, they are taken over from the
    /// Chromium profile of version 4 if one is given.
    ///
    /// An error means that the file or the profile exists but cannot be read now, because another
    /// program uses it. The user's choices are still in there, so nothing may be saved until this
    /// works. The error is the message for a change that is made in the meantime.
    pub fn load(data_dir: &Path, old_profile: Option<&Path>) -> Result<Self, String> {
        if let Some(value) = read_settings(data_dir, GALLERY_FILE, "gallery")? {
            return Ok(Self::from_json(&value));
        }
        let settings = old_profile.map(Self::from_old_profile).transpose()?;
        let Some(settings) = settings.flatten() else {
            return Ok(Self::default());
        };
        // If this fails, the next start takes them over again.
        let _ = settings.save(data_dir);
        Ok(settings)
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let mut content = json!({
            "favorites": self.favorites,
            "livingContact": self.living_contact,
            "captureFrames": frames_to_json(&self.capture_frames),
            "loopSearchSeconds": self.loop_search_seconds.clamp(1, MAX_LOOP_SEARCH_SECONDS),
        });
        if !self.whole_window_frames.is_empty() {
            content["wholeWindowFrames"] = frames_to_json(&self.whole_window_frames);
        }
        write_settings(data_dir, GALLERY_FILE, &content)
    }

    fn from_json(value: &Value) -> Self {
        let mut seen = HashSet::new();
        let favorites = value["favorites"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        let seconds = value["loopSearchSeconds"]
            .as_f64()
            .filter(|seconds| *seconds >= 1.0);
        Self {
            favorites: favorites
                .filter(|id| seen.insert(*id))
                .map(str::to_owned)
                .collect(),
            living_contact: value["livingContact"] == true,
            capture_frames: frames_from_json(&value["captureFrames"]),
            whole_window_frames: frames_from_json(&value["wholeWindowFrames"]),
            loop_search_seconds: seconds.map_or(DEFAULT_LOOP_SEARCH_SECONDS, |seconds| {
                (seconds as u32).min(MAX_LOOP_SEARCH_SECONDS)
            }),
        }
    }

    /// `None` if there is nothing to take over.
    fn from_old_profile(profile: &Path) -> Result<Option<Self>, String> {
        let stored = read_local_storage(profile).map_err(|_| in_use("gallery"))?;
        // All of these values are JSON.
        let fields: Map<String, Value> = [
            ("favorites", "ck3-favorites"),
            ("livingContact", "ck3-living-contact"),
            ("wholeWindowFrames", "ck3-live-capture-crops-v1"),
            (
                "loopSearchSeconds",
                "ck3-live-capture-loop-search-seconds-v1",
            ),
        ]
        .into_iter()
        .filter_map(|(key, old_key)| {
            Some((key.to_owned(), parse_json(stored.get(old_key)?.as_bytes())?))
        })
        .collect();
        Ok((!fields.is_empty()).then(|| Self::from_json(&fields.into())))
    }
}

fn frames_from_json(value: &Value) -> CaptureFrames {
    let frames = value.as_object().into_iter().flatten();
    let frame = |(size, frame): (&String, &Value)| {
        let (width, height) = size.split_once('x')?;
        let size = (width.parse().ok()?, height.parse().ok()?);
        Some((size, CaptureFrame::from_json(frame)?))
    };
    frames.filter_map(frame).collect()
}

fn frames_to_json(frames: &CaptureFrames) -> Value {
    let frame = |((width, height), frame): (&(u32, u32), &CaptureFrame)| {
        (format!("{width}x{height}"), frame.to_json())
    };
    Value::Object(frames.iter().map(frame).collect())
}

impl CaptureFrame {
    fn from_json(value: &Value) -> Option<Self> {
        let frame = Self {
            center_x: value["centerX"].as_f64()?,
            center_y: value["centerY"].as_f64()?,
            size: value["size"].as_f64()?,
        };
        let relative = 0.0..=1.0;
        (relative.contains(&frame.center_x)
            && relative.contains(&frame.center_y)
            && relative.contains(&frame.size)
            && frame.size > 0.0)
            .then_some(frame)
    }

    fn to_json(self) -> Value {
        json!({ "centerX": self.center_x, "centerY": self.center_y, "size": self.size })
    }
}

/// The settings of the dock in the game, in `ui-settings.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockPreferences {
    pub enabled: bool,
    pub position: DockPosition,
    /// The name of the collection that new characters go to. It may no longer exist.
    pub collection: String,
    pub live_link: LiveLink,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockPosition {
    Left,
    #[default]
    Center,
    Right,
}

/// Whether the gallery may read and write the memory of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveLink {
    /// The user was not asked yet.
    #[default]
    Undecided,
    Declined,
    /// The user agreed, but turned it off again.
    Off,
    On,
}

impl Default for DockPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            position: DockPosition::default(),
            collection: String::new(),
            live_link: LiveLink::default(),
        }
    }
}

impl DockPreferences {
    /// Reads the settings of the dock. An error means the same as in [`Settings::load`].
    pub fn load(data_dir: &Path) -> Result<Self, String> {
        let value = read_settings(data_dir, DOCK_FILE, "dock")?;
        Ok(value.map_or_else(Self::default, |value| Self::from_json(&value)))
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        write_settings(data_dir, DOCK_FILE, &self.to_json())
    }

    fn from_json(value: &Value) -> Self {
        let live_link = &value["liveLink"];
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(true),
            position: match value["position"].as_str() {
                Some("left") => DockPosition::Left,
                Some("right") => DockPosition::Right,
                _ => DockPosition::Center,
            },
            collection: collection_name(value["collection"].as_str().unwrap_or_default()),
            live_link: match live_link["decision"].as_str() {
                Some("enabled") if live_link["enabled"] == true => LiveLink::On,
                Some("enabled") => LiveLink::Off,
                Some("declined") => LiveLink::Declined,
                _ => LiveLink::Undecided,
            },
        }
    }

    fn to_json(&self) -> Value {
        let position = match self.position {
            DockPosition::Left => "left",
            DockPosition::Center => "center",
            DockPosition::Right => "right",
        };
        let (decision, enabled) = match self.live_link {
            LiveLink::Undecided => ("undecided", false),
            LiveLink::Declined => ("declined", false),
            LiveLink::Off => ("enabled", false),
            LiveLink::On => ("enabled", true),
        };
        json!({
            "enabled": self.enabled,
            "position": position,
            "collection": collection_name(&self.collection),
            "liveLink": { "decision": decision, "enabled": enabled },
        })
    }
}

fn collection_name(name: &str) -> String {
    shorten(trim(name), MAX_NAME_LENGTH).to_owned()
}

/// `None` if there is no such file. A damaged one holds nothing to protect and counts as missing.
fn read_settings(data_dir: &Path, name: &str, subject: &str) -> Result<Option<Value>, String> {
    let bytes = read_existing(&data_dir.join(name)).map_err(|_| in_use(subject))?;
    let value = bytes.and_then(|bytes| parse_json(&bytes));
    Ok(value.filter(Value::is_object))
}

fn in_use(subject: &str) -> String {
    format!(
        "Nothing was saved, because another program is using your {subject} settings. Try again in a moment."
    )
}

fn write_settings(data_dir: &Path, name: &str, content: &Value) -> Result<(), String> {
    let file = data_dir.join(name);
    fs::create_dir_all(data_dir)
        .and_then(|()| Replacement::write(&file, content)?.commit())
        .map_err(file_error(&file))
}
