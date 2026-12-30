//! A character's pictures: showing, adding, framing, choosing the cover, deleting.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use archive::{Character, Crop, MAX_PORTRAITS, now};
use rune::{FileDialogOptions, Image, ImageCache, Pixels, Player, Tx, WakeKey, Waker};

use super::{Dialog, Focus, Gallery};
use crate::windows::own_window;

/// The side of the square in which a portrait is framed, in points.
pub const STAGE: f32 = 480.0;
const PORTRAIT: u32 = archive::PORTRAIT_SIZE as u32;
const MAX_SOURCE_BYTES: u64 = 50 * 1024 * 1024;
/// How many pictures stay loaded that nothing on screen shows any more.
const KEPT_PICTURES: usize = 120;
/// Seconds until the gallery looks again whether the game hides it.
const HIDDEN_LOOK: f64 = 0.3;
const HIDDEN_WAKE: WakeKey = WakeKey::new(1);

#[derive(Clone)]
pub enum Picture {
    Still(Image),
    Loop(Player),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PictureSize {
    Thumb,
    Card,
    Large,
}

/// The file, how large it is shown, and the scale of the display in percent.
type PictureKey = (PathBuf, PictureSize, u32);

/// Pictures are read and decoded elsewhere. The view asks for one and shows it once it is there.
#[derive(Default)]
pub struct PortraitCache {
    images: Option<ImageCache>,
    waker: Option<Waker>,
    entries: RefCell<HashMap<PictureKey, (Picture, u64)>>,
    round: Cell<u64>,
}

impl PortraitCache {
    pub fn set_waker(&mut self, waker: Waker) {
        self.images = Some(ImageCache::new(waker.clone()));
        self.waker = Some(waker);
    }

    pub fn images(&self) -> Option<&ImageCache> {
        self.images.as_ref()
    }

    /// Starts a new look at the gallery and lets go of pictures that were not shown for long.
    pub fn next_round(&self) {
        let round = self.round.get() + 1;
        self.round.set(round);
        let mut entries = self.entries.borrow_mut();
        if entries.len() > KEPT_PICTURES {
            let mut rounds: Vec<u64> = entries.values().map(|(_, last)| *last).collect();
            rounds.sort_unstable();
            let oldest = rounds[rounds.len() - KEPT_PICTURES].min(round - 1);
            entries.retain(|_, (_, last)| *last >= oldest);
        }
    }

    pub fn picture(&self, path: &Path, size: PictureSize, scale: f32) -> Option<Picture> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        let extension = extension.unwrap_or_default();
        let is_loop = matches!(extension.as_str(), "webm" | "mp4");
        /* Loops and animated pictures look the same at every size, so one of each is enough.
        Others are decoded just as large as they are shown, which depends on the display. */
        let (size, percent) = if is_loop || extension == "gif" {
            (PictureSize::Large, 100)
        } else {
            (size, (scale * 100.0).round() as u32)
        };
        let mut entries = self.entries.borrow_mut();
        let key = (path.to_owned(), size, percent);
        if let Some((picture, last)) = entries.get_mut(&key) {
            *last = self.round.get();
            return Some(picture.clone());
        }
        let images = self.images.as_ref()?;
        let picture = if is_loop {
            let player = Player::video_only(path.to_owned());
            player.set_looping(true);
            if let Some(waker) = &self.waker {
                player.set_waker(waker.clone());
            }
            Picture::Loop(player)
        } else if extension == "gif" {
            Picture::Still(images.file(path, 0.0, scale))
        } else {
            let points = match size {
                PictureSize::Thumb => 80.0,
                PictureSize::Card => 360.0,
                PictureSize::Large => 900.0,
            };
            Picture::Still(images.file_scaled(path, points, scale))
        };
        entries.insert(key, (picture.clone(), self.round.get()));
        Some(picture)
    }
}

/// A picture that is on its way into the archive.
#[derive(Clone)]
pub enum Source {
    Still {
        rgba: Arc<[u8]>,
        width: u32,
        height: u32,
    },
    Gif {
        bytes: Arc<[u8]>,
        width: u32,
        height: u32,
        frames: usize,
        animated: bool,
    },
}

impl Source {
    pub fn size(&self) -> (f32, f32) {
        let (Source::Still { width, height, .. } | Source::Gif { width, height, .. }) = self;
        (*width as f32, *height as f32)
    }

    /// Reads a picture. Only animated ones keep their file, to be cropped picture by picture.
    pub fn read(bytes: Vec<u8>) -> Result<Source, String> {
        if bytes.len() as u64 > MAX_SOURCE_BYTES {
            return Err("Portrait exceeds the 50 MB file-size limit.".into());
        }
        if bytes.starts_with(b"GIF8") {
            let info = archive::inspect_gif(&bytes)?;
            return Ok(Source::Gif {
                width: info.width,
                height: info.height,
                frames: info.frames,
                animated: info.animated,
                bytes: bytes.into(),
            });
        }
        let unreadable = || "The clipboard image could not be decoded.".to_owned();
        let image = ImageCache::new(Arc::new(|| {})).load(bytes);
        image.wait().map_err(|_| unreadable())?;
        let (width, height, rgba) = image.pixels().to_rgba().ok_or_else(unreadable)?;
        Ok(Source::Still {
            rgba: rgba.into(),
            width,
            height,
        })
    }

    pub fn read_file(path: &Path) -> Result<Source, String> {
        let size = std::fs::metadata(path)
            .map_err(|error| error.to_string())?
            .len();
        if size > MAX_SOURCE_BYTES {
            return Err("Portrait exceeds the 50 MB file-size limit.".into());
        }
        Source::read(std::fs::read(path).map_err(|error| error.to_string())?)
    }
}

pub struct CropSession {
    /// Different for every picture that is framed.
    number: u64,
    pub source: Source,
    pub character: String,
    pub preview: Pixels,
    /// From 1, where the picture just covers the square, to 3.
    pub zoom: f32,
    pub offset: [f32; 2],
    pub saving: bool,
    drag_start: [f32; 2],
}

impl CropSession {
    fn new(source: Source, character: String, images: Option<&ImageCache>) -> CropSession {
        let preview = match (&source, images) {
            (
                Source::Still {
                    rgba,
                    width,
                    height,
                },
                _,
            ) => Pixels::from_shared(*width, *height, rgba.clone()),
            (Source::Gif { bytes, .. }, Some(images)) => {
                images.load(bytes.clone()).pixels().clone()
            }
            (Source::Gif { .. }, None) => Pixels::new(),
        };
        let mut session = CropSession {
            number: 0,
            source,
            character,
            preview,
            zoom: 1.0,
            offset: [0.0; 2],
            saving: false,
            drag_start: [0.0; 2],
        };
        session.reset();
        session
    }

    fn scale(&self) -> f32 {
        let (width, height) = self.source.size();
        (STAGE / width).max(STAGE / height) * self.zoom
    }

    /// The size of the whole picture on screen.
    pub fn shown_size(&self) -> (f32, f32) {
        let (width, height) = self.source.size();
        (width * self.scale(), height * self.scale())
    }

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        let (width, height) = self.shown_size();
        self.offset = [(STAGE - width) / 2.0, (STAGE - height) / 2.0];
    }

    fn keep_covered(&mut self) {
        let (width, height) = self.shown_size();
        /* The shorter side can come out a hair smaller than the square. */
        self.offset[0] = self.offset[0].clamp((STAGE - width).min(0.0), 0.0);
        self.offset[1] = self.offset[1].clamp((STAGE - height).min(0.0), 0.0);
    }

    pub fn grab(&mut self) {
        self.drag_start = self.offset;
    }

    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.offset = [self.drag_start[0] + dx, self.drag_start[1] + dy];
        self.keep_covered();
    }

    /// Zooms around the middle of the square.
    pub fn zoom_to(&mut self, zoom: f32) {
        let before = self.scale();
        self.zoom = zoom.clamp(1.0, 3.0);
        let ratio = self.scale() / before;
        let middle = STAGE / 2.0;
        self.offset = self.offset.map(|offset| middle - (middle - offset) * ratio);
        self.keep_covered();
    }

    fn crop(&self) -> Crop {
        let scale = f64::from(self.scale());
        Crop {
            x: f64::from(-self.offset[0]) / scale,
            y: f64::from(-self.offset[1]) / scale,
            size: f64::from(STAGE) / scale,
        }
    }

    pub fn output(&self) -> String {
        match &self.source {
            Source::Gif {
                frames,
                animated: true,
                ..
            } => {
                format!("Output: 450 × 450 animated GIF · {frames} frames")
            }
            Source::Gif { .. } => "Output: 450 × 450 GIF".into(),
            Source::Still { .. } => "Output: 450 × 450 PNG".into(),
        }
    }
}

pub fn portraits_full() -> String {
    format!("This character already has {MAX_PORTRAITS} portrait variants.")
}

impl Gallery {
    pub fn picture(
        &self,
        character: &Character,
        variant: usize,
        size: PictureSize,
        scale: f32,
    ) -> Option<Picture> {
        let image = character
            .images
            .get(variant)
            .filter(|image| !image.is_empty())?;
        let path = archive::resolve_image(&self.data_dir, image);
        self.portraits.picture(&path, size, scale)
    }

    /// Whether recorded loops may play now. A dialog in front stops every loop behind it.
    pub fn loops_play(&self) -> bool {
        self.dialog.is_none() && !self.hidden
    }

    /// The gallery came to the front, or another window did.
    pub fn focus_changed(&mut self, focused: bool, tx: &mut Tx) {
        self.in_front = focused;
        if focused {
            self.set_hidden(false, tx);
        }
    }

    /// Looks whether the game hides the gallery while another window is in front. True if that
    /// has changed.
    ///
    /// Rune notices by itself when other windows cover one, and then draws nothing. It leaves out
    /// windows without a title bar, because many of them can be seen through.
    pub(super) fn look_if_hidden(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.in_front || now < self.next_hidden_look {
            return false;
        }
        let window = own_window(crate::TITLE).map(|window| window as isize);
        /* A minimized gallery is drawn, and so looks again, as soon as it is back. */
        let Some(window) = window.filter(|&window| !capture::is_minimized(window)) else {
            return false;
        };
        self.next_hidden_look = now + HIDDEN_LOOK;
        /* Neither loops that play nor a gallery at rest would make it look again. */
        tx.wake_at_key(HIDDEN_WAKE, self.next_hidden_look);
        self.set_hidden(capture::is_behind_game(window), tx)
    }

    /// Nobody can see the portraits behind the game, so they stand still there.
    pub(crate) fn set_hidden(&mut self, hidden: bool, tx: &mut Tx) -> bool {
        let changed = hidden != self.hidden;
        if changed {
            self.hidden = hidden;
            tx.set_animated_images_paused(hidden);
        }
        changed
    }

    /// The portrait Quick Look shows: the chosen variant, or else the cover.
    pub fn viewed_variant(&self, character: &Character) -> usize {
        self.variant
            .filter(|&at| at < character.images.len())
            .unwrap_or(character.cover())
    }

    pub fn start_crop(&mut self, source: Source, character: String) {
        let mut session = CropSession::new(source, character, self.portraits.images());
        self.crops += 1;
        session.number = self.crops;
        self.dialog = Some(Dialog::Crop(session));
    }

    /// Shows a pasted picture: to be framed for the open character, or to start a new one.
    pub fn use_source(&mut self, source: Source, target: Option<String>, tx: &mut Tx) {
        let Some(id) = target else {
            return self.new_character(Some(source), None);
        };
        if self.character(&id).is_none() {
            return self.inform("The selected character is no longer available.", tx);
        }
        if self.is_sample() {
            let start = "Start an empty gallery before adding your own portraits.";
            return self.inform(start, tx);
        }
        if !self.has_room_for_portrait(&id) {
            return self.inform(portraits_full(), tx);
        }
        self.start_crop(source, id);
    }

    pub fn choose_portrait(&mut self, tx: &mut Tx) {
        let Some(id) = self.selected_character().map(|c| c.id.clone()) else {
            return self.inform("Choose a character first.", tx);
        };
        if self.is_sample() {
            let start = "Start an empty gallery before adding your own portraits.";
            return self.inform(start, tx);
        }
        if !self.has_room_for_portrait(&id) {
            return self.inform(portraits_full(), tx);
        }
        let types = ["png", "jpg", "jpeg", "bmp", "gif", "webp"]
            .map(String::from)
            .to_vec();
        let options = FileDialogOptions {
            filters: vec![("Portrait images".into(), types)],
            ..Default::default()
        };
        tx.open_file(options, move |s: &mut Gallery, answer, _| {
            let Some(path) = answer.ok().flatten() else {
                return;
            };
            let data_dir = s.data_dir.clone();
            let owner = id.clone();
            let add = move || {
                /* A moving picture is framed first. Others are taken as they are. */
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
                {
                    return Source::read_file(&path).map(Err);
                }
                archive::copy_portrait(&data_dir, &owner, &path).map(Ok)
            };
            s.in_background(add, move |s, result, tx| match result {
                Ok(Ok(file)) => {
                    let image = file.display().to_string();
                    s.add_portrait(
                        &id,
                        image,
                        false,
                        "Portrait variant added.",
                        tx,
                        |_, _, _| {},
                    );
                }
                /* The user may have opened something else meanwhile. */
                Ok(Err(source)) if s.dialog.is_none() => s.use_source(source, Some(id), tx),
                Ok(Err(_)) => {}
                Err(error) => s.inform(error, tx),
            });
        });
    }

    /// Adds a saved picture to its character. `cover` puts it first and makes it the cover.
    pub fn add_portrait(
        &mut self,
        id: &str,
        image: String,
        cover: bool,
        message: &'static str,
        tx: &mut Tx,
        then: impl FnOnce(&mut Gallery, bool, &mut Tx) + 'static,
    ) {
        let has_room = self.has_room_for_portrait(id);
        let Some(character) = self.character_mut(id).filter(|_| has_room) else {
            self.delete_unused(vec![image], |_, _, _| {});
            /* Others can have been added since this one was chosen. */
            let problem = match self.character(id) {
                Some(_) => portraits_full(),
                None => "The selected character is no longer available.".into(),
            };
            self.inform(problem, tx);
            return then(self, false, tx);
        };
        let (id, before) = (id.to_owned(), (character.cover_index, character.modified));
        if cover {
            character.images.insert(0, image.clone());
            character.cover_index = 0;
        } else {
            character.images.push(image.clone());
        }
        character.modified = Some(now());
        self.variant = None;
        self.save(tx, move |s, saved, tx| {
            if saved {
                s.done(message, tx);
            } else {
                if let Some(character) = s.character_mut(&id) {
                    character.images.retain(|other| *other != image);
                    (character.cover_index, character.modified) = before;
                }
                s.delete_unused(vec![image], |_, _, _| {});
            }
            then(s, saved, tx);
        });
    }

    pub fn save_crop(&mut self, tx: &mut Tx) {
        let Some(Dialog::Crop(session)) = &mut self.dialog else {
            return;
        };
        if session.saving {
            return;
        }
        let (id, number) = (session.character.clone(), session.number);
        let (source, crop) = (session.source.clone(), session.crop());
        session.saving = true;
        if self.character(&id).is_none() {
            self.dialog = None;
            return self.inform("The selected character is no longer available.", tx);
        }
        let (data_dir, owner) = (self.data_dir.clone(), id.clone());
        let save = move || {
            let (bytes, extension) = match source {
                Source::Gif { bytes, .. } => (archive::crop_gif(&bytes, crop)?, "gif"),
                Source::Still {
                    rgba,
                    width,
                    height,
                } => (
                    png(&archive::crop_still(&rgba, width, height, crop)?)?,
                    "png",
                ),
            };
            let file = archive::save_portrait(&data_dir, &owner, &bytes, extension)?;
            Ok::<_, String>(file.display().to_string())
        };
        self.in_background(save, move |s, result, tx| {
            let open = matches!(&s.dialog, Some(Dialog::Crop(crop)) if crop.number == number);
            match result {
                /* Cancelled in the meantime: nothing of it may stay behind. */
                Ok(image) if !open => s.delete_unused(vec![image], |_, _, _| {}),
                Ok(image) => {
                    s.dialog = None;
                    s.add_portrait(
                        &id,
                        image,
                        true,
                        "Clipboard portrait added.",
                        tx,
                        |_, _, _| {},
                    );
                }
                Err(error) if open => {
                    if let Some(Dialog::Crop(session)) = &mut s.dialog {
                        session.saving = false;
                    }
                    s.inform(error, tx);
                }
                Err(_) => {}
            }
        });
    }

    pub fn cycle_cover(&mut self, id: &str, forward: bool, tx: &mut Tx) {
        if self.is_sample() {
            return;
        }
        let Some(character) = self.character_mut(id) else {
            return;
        };
        let count = character.images.len();
        if count < 2 {
            return;
        }
        let step = if forward { 1 } else { count - 1 };
        character.cover_index = (character.cover() + step) % count;
        self.save(tx, |_, _, _| {});
    }

    pub fn choose_variant(&mut self, variant: usize) {
        self.focus = Focus::Portrait;
        self.variant = Some(variant);
    }

    pub fn ask_delete_portrait(&mut self) {
        let count = self.selected_character().map_or(0, |c| c.images.len());
        if self.variant.is_some_and(|variant| variant < count) {
            self.dialog = Some(Dialog::DeletePortrait);
        }
    }

    pub fn delete_portrait(&mut self, tx: &mut Tx) {
        self.dialog = None;
        let (Some(id), Some(variant)) = (self.selected.clone(), self.variant) else {
            return;
        };
        let Some(character) = self.character_mut(&id) else {
            return;
        };
        if variant >= character.images.len() {
            return;
        }
        let before = (character.cover_index, character.modified);
        let cover = character.cover();
        let image = character.images.remove(variant);
        let left = character.images.len();
        character.cover_index = match variant {
            _ if left == 0 => 0,
            at if at < cover => cover - 1,
            at if at == cover => at.min(left - 1),
            _ => cover,
        };
        character.modified = Some(now());
        self.variant = left.checked_sub(1).map(|last| variant.min(last));
        self.focus = if left > 0 {
            Focus::Portrait
        } else {
            Focus::Character
        };
        self.save(tx, move |s, saved, tx| {
            if saved {
                s.done("Portrait variant deleted.", tx);
                return s.delete_unused(vec![image], |s, left, tx| {
                    if left > 0 {
                        let error = "The portrait was removed from the record, but its file could not be deleted.";
                        s.inform(error, tx);
                    }
                });
            }
            if let Some(character) = s.character_mut(&id) {
                let index = variant.min(character.images.len());
                character.images.insert(index, image);
                (character.cover_index, character.modified) = before;
            }
            if s.selected == Some(id) && s.dialog.is_none() {
                s.focus = Focus::Portrait;
                s.variant = Some(variant);
            }
        });
    }
}

pub fn png(rgba: &[u8]) -> Result<Vec<u8>, String> {
    rune::encode_png_rgba8(PORTRAIT, PORTRAIT, rgba).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(width: u32, height: u32) -> CropSession {
        let rgba = vec![255; (width * height * 4) as usize].into();
        CropSession::new(
            Source::Still {
                rgba,
                width,
                height,
            },
            "a".into(),
            None,
        )
    }

    #[test]
    fn a_picture_starts_centered_and_always_covers_the_square() {
        let mut crop = session(960, 480);
        assert_eq!(crop.shown_size(), (960.0, 480.0));
        assert_eq!(crop.offset, [-240.0, 0.0]);
        crop.grab();
        crop.drag(9999.0, 9999.0);
        assert_eq!(crop.offset, [0.0, 0.0]);
        crop.drag(-9999.0, -9999.0);
        assert_eq!(crop.offset, [-480.0, 0.0]);
    }

    #[test]
    fn zooming_keeps_the_middle_in_place() {
        let mut crop = session(480, 480);
        crop.zoom_to(2.0);
        assert_eq!(crop.offset, [-240.0, -240.0]);
        let area = crop.crop();
        assert_eq!((area.x, area.y, area.size), (120.0, 120.0, 240.0));
        crop.zoom_to(9.0);
        assert_eq!(crop.zoom, 3.0);
        crop.zoom_to(0.1);
        assert_eq!((crop.zoom, crop.offset), (1.0, [0.0, 0.0]));
    }

    #[test]
    fn a_picture_of_any_size_can_be_dragged() {
        for side in 1..=4000 {
            for (width, height) in [(side, side), (side, side + 400), (side + 403, side)] {
                let source = Source::Gif {
                    bytes: Arc::new([]),
                    width,
                    height,
                    frames: 1,
                    animated: false,
                };
                let mut session = CropSession::new(source, "a".into(), None);
                session.grab();
                session.drag(-9999.0, 9999.0);
                session.zoom_to(3.0);
                session.zoom_to(1.0);
                let crop = session.crop();
                assert!(crop.x >= 0.0 && crop.y >= 0.0);
            }
        }
    }
}
