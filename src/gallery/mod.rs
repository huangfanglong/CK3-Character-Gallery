//! What the gallery knows: the archive, what is open and selected, and the dialog in front.
//! The view only reads it. Everything the user does is a method here.

mod appearance;
mod archive_io;
mod clipboard;
mod compare;
mod edits;
mod keys;
mod library;
mod portraits;
mod reorder;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use archive::{Collection, Settings, SortMode};
use rune::{AppHandle, TextEdit, Tx};

pub use appearance::{Appearance, ColorField, PRESETS, from_hsv};
pub use archive_io::{Saver, Saves};
pub use compare::{Comparison, ComparisonTab};
pub use keys::on_key;
pub use library::Place;
pub use portraits::{
    CropSession, Picture, PictureSize, PortraitCache, STAGE, Source, png, portraits_full,
};
pub use reorder::Reorder;

use crate::capture_window::CaptureWindow;
use crate::dock::Dock;
use crate::hud::Hud;
use crate::live::LiveCapture;
use crate::ui::moment::Moment;

pub const TOAST_SECONDS: f64 = 3.5;

/// Until the archive has been read and shown, nothing may be saved: it would replace the
/// user's archive with what little the gallery shows.
#[derive(Clone, Debug, PartialEq)]
pub enum ArchiveState {
    Opening,
    Open,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Cards,
    Compact,
    Table,
}

/// What Delete refers to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Character,
    Portrait,
    Collection,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuickTab {
    #[default]
    Overview,
    Dna,
    Notes,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub without_dna: bool,
    pub favorites: bool,
    pub tags: BTreeSet<String>,
}

impl Filters {
    pub fn count(&self) -> usize {
        usize::from(self.without_dna) + usize::from(self.favorites) + self.tags.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    View,
    Help,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Popup {
    Menu(Menu),
    Filters,
    Sort,
    /// `from` is the key of the element whose menu it is.
    Context {
        x: f32,
        y: f32,
        on: ContextTarget,
        from: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContextTarget {
    Collection(String),
    Collections,
    Character(String),
    Characters,
}

/// A name that is being edited where it stands.
pub enum Rename {
    Collection { name: String, edit: TextEdit },
    Character { id: String, edit: TextEdit },
}

/// The title field in Quick Look. It remembers its character, because the selection can
/// change before the field loses focus.
#[derive(Default)]
pub struct TitleField {
    pub id: String,
    pub edit: TextEdit,
}

/// What is entered belongs to the character it was opened for, whatever is selected by then.
pub enum Dialog {
    LiveLinkConsent,
    NewCharacter {
        name: TextEdit,
        portrait: Option<Source>,
        dna: Option<String>,
    },
    NewCollection {
        name: TextEdit,
    },
    RenameCollection {
        name: TextEdit,
    },
    DeleteCollection,
    DeleteCollections,
    Import {
        folder: PathBuf,
        name: TextEdit,
        busy: bool,
    },
    ReplaceExport {
        folder: PathBuf,
    },
    Manage {
        character: String,
        name: TextEdit,
    },
    Transfer {
        ids: Vec<String>,
        to: String,
        choosing: bool,
    },
    Notes {
        character: String,
        text: TextEdit,
    },
    Dna {
        character: String,
        text: TextEdit,
        /// Pasted DNA only has to be confirmed.
        pasted: bool,
    },
    ReplaceDna {
        dna: String,
    },
    Appearance(Appearance),
    DeleteCharacter,
    DeleteCharacters,
    DeletePortrait,
    Crop(CropSession),
    Capture(Box<CaptureWindow>),
    DockGuide,
    Licenses,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
}

pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub message: String,
    ends: Option<f64>,
}

pub struct Gallery {
    pub archive: ArchiveState,
    pub data_dir: PathBuf,
    pub collections: Vec<Collection>,
    /// The user's own, still empty collections while a sample is shown in their place.
    pub own: Option<Vec<Collection>>,
    pub warning: Option<String>,
    pub settings: Settings,
    /// False while another program holds the settings file.
    settings_loaded: bool,
    next_settings_look: f64,
    last_export_folder: Option<PathBuf>,

    /// The open collection. In the view of all characters it follows the selection, so that
    /// every change reaches the collection that owns the character.
    pub open: String,
    pub all: bool,
    pub selected: Option<String>,
    pub focus: Focus,
    pub variant: Option<usize>,
    pub quick_tab: QuickTab,
    pub title: TitleField,
    pub rename: Option<Rename>,

    pub query: TextEdit,
    pub collection_query: TextEdit,
    pub filters: Filters,
    pub sort: SortMode,
    pub view: View,
    /// The characters chosen in selection mode, `None` outside of it.
    pub picked: Option<BTreeSet<String>>,
    pub picked_collections: Option<BTreeSet<String>>,
    pub comparison: Comparison,
    pub hovered: Option<String>,
    /// How many cards the grid shows beside each other, set while it is drawn.
    pub columns: Cell<usize>,
    /// Whether Quick Look last went to the next character or to the previous one.
    pub stepped_forward: bool,
    pub reorder: Option<Reorder>,

    pub popup: Option<Popup>,
    pub dialog: Option<Dialog>,
    pub toast: Option<Toast>,
    toasts: u64,
    /// The wave in Quick Look after DNA was copied.
    pub wave: Option<Moment>,

    pub portraits: PortraitCache,
    /// The game hides all of the gallery, so no portrait has to move.
    hidden: bool,
    next_hidden_look: f64,
    /// Whether the gallery is the window with the keyboard.
    in_front: bool,
    crops: u64,
    /// The portrait that is being taken from the game.
    pub live: Option<LiveCapture>,
    pub(crate) captures: u64,
    pub hud: Hud,
    pub dock: Dock,
    pub(crate) app: AppHandle<Gallery>,
    pub(crate) saver: Arc<Saver>,
    saves: Saves,
    /// Something changed that the dock shows as well.
    pub(crate) dock_changed: bool,
}

impl Gallery {
    pub fn new(data_dir: PathBuf, app: AppHandle<Gallery>, saver: Arc<Saver>) -> Gallery {
        Gallery {
            archive: ArchiveState::Opening,
            data_dir,
            collections: Vec::new(),
            own: None,
            warning: None,
            settings: Settings::default(),
            settings_loaded: false,
            next_settings_look: 0.0,
            last_export_folder: None,
            open: String::new(),
            all: false,
            selected: None,
            focus: Focus::default(),
            variant: None,
            quick_tab: QuickTab::default(),
            title: TitleField::default(),
            rename: None,
            query: TextEdit::default(),
            collection_query: TextEdit::default(),
            filters: Filters::default(),
            sort: SortMode::Recent,
            view: View::default(),
            picked: None,
            picked_collections: None,
            comparison: Comparison::default(),
            hovered: None,
            columns: Cell::new(1),
            stepped_forward: true,
            reorder: None,
            popup: None,
            dialog: None,
            toast: None,
            toasts: 0,
            wave: None,
            portraits: PortraitCache::default(),
            hidden: false,
            next_hidden_look: 0.0,
            in_front: false,
            crops: 0,
            live: None,
            captures: 0,
            hud: Hud::default(),
            dock: Dock::default(),
            app,
            saver,
            saves: Saves::default(),
            dock_changed: false,
        }
    }

    /// A sample stands in for an archive without characters. Nothing of it is ever saved.
    pub fn is_sample(&self) -> bool {
        self.own.is_some()
    }

    pub fn show_toast(&mut self, kind: ToastKind, message: impl Into<String>, tx: &mut Tx) {
        let message = message.into();
        tx.announce(message.as_str(), rune::LiveRegion::Polite);
        tx.wake_after(std::time::Duration::from_secs_f64(TOAST_SECONDS + 0.05));
        self.toasts += 1;
        self.toast = Some(Toast {
            id: self.toasts,
            kind,
            message,
            ends: None,
        });
    }

    pub fn done(&mut self, message: impl Into<String>, tx: &mut Tx) {
        self.show_toast(ToastKind::Success, message, tx);
    }

    pub fn inform(&mut self, message: impl Into<String>, tx: &mut Tx) {
        self.show_toast(ToastKind::Info, message, tx);
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }
}

/// Runs before every frame. True when something on screen changed.
pub fn poll(s: &mut Gallery, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(toast) = &mut s.toast {
        let ends = *toast.ends.get_or_insert(now + TOAST_SECONDS);
        if now >= ends {
            s.toast = None;
            changed = true;
        }
    }
    if s.wave.is_some_and(|wave| wave.is_over(now)) {
        s.wave = None;
        changed = true;
    }
    changed | s.look_if_hidden(now, tx) | s.poll_settings(now, tx) | s.poll_dock(now, tx)
}
