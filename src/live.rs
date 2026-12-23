//! A portrait taken from the game: its frame, the hotkey, snapshots and recorded loops. The
//! gallery's capture window and the dock over the game share this, and only one of them can
//! take a portrait at a time.

use archive::CaptureFrame;
use capture::geometry::{Crop, Normalized, Size};
use capture::settings::MAX_DURATION;
use capture::{Event, Grabber, Preview, Recorder, Shown};
use rune::{ShortcutId, Tx};

use crate::gallery::{Dialog, Gallery, png, portraits_full};

/// The hotkeys to choose from. They work while the game has the keyboard.
pub const HOTKEYS: [&str; 4] = [
    "Ctrl + Alt + G",
    "Ctrl + Shift + G",
    "Ctrl + Alt + R",
    "Ctrl + Shift + R",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The gallery's capture window, for a window of the game the user chose.
    Window,
    /// The dock, for the game in front.
    Dock,
}

/// Times are milliseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waits for the first picture.
    Opening,
    /// The frame can be moved.
    Ready,
    Starting,
    Recording {
        since: u64,
    },
    /// `finishing` once the user no longer wants to wait for a smooth loop.
    Searching {
        until: u64,
        finishing: bool,
    },
    Saving,
}

pub struct LiveCapture {
    id: u64,
    pub place: Place,
    pub character: String,
    hwnd: isize,
    /// The size of the game's own picture, in pixels.
    pub picture: Size,
    pub crop: Crop,
    pub phase: Phase,
    shortcut: Option<ShortcutId>,
    preview: Option<Preview>,
    recorder: Option<Recorder>,
}

impl LiveCapture {
    /// The picture that was recorded last.
    pub fn recorded(&self) -> Option<std::sync::Arc<capture::Frame>> {
        self.recorder.as_ref()?.picture()
    }

    fn refit(&mut self, picture: Size) {
        let same_part = self.crop.normalized(self.picture).restored(picture);
        self.crop = same_part.unwrap_or(Crop::largest(picture));
        self.picture = picture;
    }
}

impl Gallery {
    fn saved_crop(&self, picture: Size) -> Crop {
        let saved = self
            .settings
            .capture_frames
            .get(&(picture.width, picture.height));
        let saved = saved.and_then(|frame| {
            let CaptureFrame {
                center_x,
                center_y,
                size,
            } = *frame;
            Normalized {
                center_x,
                center_y,
                size,
            }
            .restored(picture)
        });
        saved.unwrap_or(Crop::largest(picture))
    }

    /// Prepares everything for a portrait of a game window: the hotkey, and for the gallery's
    /// own window a picture of the game. `picture` is its size if that is known already.
    pub fn start_live(
        &mut self,
        place: Place,
        character: &str,
        hwnd: isize,
        picture: Option<Size>,
        hotkey: usize,
    ) -> Result<(), String> {
        if self.live.is_some() {
            return Err("Another live portrait capture is already active.".into());
        }
        if !self.has_room_for_portrait(character) {
            return Err(portraits_full());
        }
        let name = HOTKEYS[hotkey];
        /* A hotkey belongs to the whole computer, so tests leave it alone. */
        let without_hotkey = cfg!(test) || rune::is_headless();
        let shortcut = name
            .parse()
            .ok()
            .filter(|_| !without_hotkey)
            .and_then(|shortcut| {
                self.app
                    .register_shortcut(shortcut, |s, tx| s.press_capture_hotkey(tx))
                    .ok()
            });
        if shortcut.is_none() && !without_hotkey {
            return Err(format!("{name} is already in use by another application."));
        }
        self.captures += 1;
        let id = self.captures;
        let preview = (place == Place::Window).then(|| {
            let app = self.app.clone();
            Preview::start(hwnd, 1280, 720, move |shown| {
                app.update(move |s, tx| s.show_preview(id, shown, tx));
            })
        });
        let size = picture.unwrap_or(Size {
            width: 0,
            height: 0,
        });
        self.live = Some(LiveCapture {
            id,
            place,
            character: character.to_owned(),
            hwnd,
            picture: size,
            crop: self.saved_crop(size),
            phase: if picture.is_some() {
                Phase::Ready
            } else {
                Phase::Opening
            },
            shortcut,
            preview,
            recorder: None,
        });
        if place == Place::Window {
            self.hud.arm(hwnd, name);
            self.hud.show(Status::Starting);
        }
        Ok(())
    }

    fn show_preview(&mut self, id: u64, shown: Result<Shown, String>, tx: &mut Tx) {
        let Some(live) = self.live.as_mut().filter(|live| live.id == id) else {
            return;
        };
        let Shown { frame, size } = match shown {
            Ok(shown) => shown,
            Err(error) if live.phase == Phase::Opening => {
                self.show_status(Status::Failed(error.clone()));
                self.release_live();
                return self.choose_another_game(error);
            }
            Err(error) => return self.cancel_live(Some(error), tx),
        };
        let is_first = live.phase == Phase::Opening;
        let resized = live.picture != size;
        if is_first {
            live.phase = Phase::Ready;
            live.picture = size;
            let crop = self.saved_crop(size);
            if let Some(live) = &mut self.live {
                live.crop = crop;
            }
            self.hud.show(Status::Armed);
        } else if resized {
            live.refit(size);
        }
        if let Some(Dialog::Capture(window)) = &mut self.dialog {
            window.show(&frame);
        }
        if is_first {
            tx.focus("capture-frame", false);
        }
        if is_first || resized {
            self.show_frame_fields();
        } else {
            tx.live_only();
        }
    }

    /// The game was moved or resized while the dock frames a portrait.
    pub fn refit_live(&mut self, picture: Size, tx: &mut Tx) {
        let Some(live) = &mut self.live else { return };
        if live.place != Place::Dock || live.picture == picture {
            return;
        }
        if live.phase == Phase::Ready {
            live.refit(picture);
        } else {
            self.cancel_live(Some("CK3 capture resolution changed.".into()), tx);
        }
    }

    /// Moves the frame. `remember` once the user let go of it.
    pub fn set_live_crop(&mut self, crop: Crop, remember: bool, tx: &mut Tx) {
        let Some(live) = self.live.as_mut().filter(|live| live.phase == Phase::Ready) else {
            return;
        };
        let picture = live.picture;
        live.crop = crop.clamped(picture);
        if remember {
            let Normalized {
                center_x,
                center_y,
                size,
            } = live.crop.normalized(picture);
            let frame = CaptureFrame {
                center_x,
                center_y,
                size,
            };
            self.change_settings(tx, |settings| {
                settings
                    .capture_frames
                    .insert((picture.width, picture.height), frame);
            });
        }
    }

    pub fn reset_live_crop(&mut self, tx: &mut Tx) {
        if let Some(live) = &self.live {
            self.set_live_crop(Crop::largest(live.picture), true, tx);
        }
    }

    /// The hotkey starts a recording, ends it and then ends the search for a smooth loop. So do
    /// the buttons that say the same.
    pub fn press_capture_hotkey(&mut self, tx: &mut Tx) {
        let Some(live) = &mut self.live else { return };
        let place = live.place;
        match &mut live.phase {
            Phase::Ready => {
                let (hwnd, crop, id) = (live.hwnd, live.crop, live.id);
                /* Both would ask the game for pictures, and the recording needs them more. */
                live.preview = None;
                live.phase = Phase::Starting;
                let app = self.app.clone();
                let seconds = self.settings.loop_search_seconds;
                live.recorder = Some(Recorder::start(hwnd, crop, seconds, move |event| {
                    app.update(move |s, tx| s.recording_event(id, event, tx));
                }));
                self.show_status(Status::Starting);
            }
            Phase::Recording { .. } => {
                if let Some(recorder) = &live.recorder {
                    recorder.press();
                }
            }
            Phase::Searching { finishing, .. } => {
                *finishing = true;
                if let Some(recorder) = &live.recorder {
                    recorder.press();
                }
            }
            Phase::Starting if place == Place::Dock => self.cancel_dock_capture(tx),
            Phase::Starting => self.cancel_live(None, tx),
            Phase::Opening | Phase::Saving => {}
        }
        self.publish_dock();
    }

    pub(crate) fn recording_event(&mut self, id: u64, event: Event, tx: &mut Tx) {
        let Some(live) = self.live.as_mut().filter(|live| live.id == id) else {
            return;
        };
        match event {
            Event::Started { at } => {
                live.phase = Phase::Recording { since: at };
                let until = MAX_DURATION.as_millis() as u64 + at;
                self.show_status(Status::Recording { since: at, until });
            }
            Event::Searching { until } => {
                live.phase = Phase::Searching {
                    until,
                    finishing: false,
                };
                self.show_status(Status::Searching { until });
            }
            Event::Saving => {
                live.phase = Phase::Saving;
                self.show_status(Status::Saving);
            }
            Event::Failed(error) => return self.cancel_live(Some(error), tx),
            Event::Finished(video) => {
                live.phase = Phase::Saving;
                live.recorder = None;
                let (data_dir, character) = (self.data_dir.clone(), live.character.clone());
                let save = move || archive::save_loop(&data_dir, &character, &video);
                self.in_background(save, move |s, saved, tx| match saved {
                    Ok(file) => s.finish_live(id, file.display().to_string(), true, tx),
                    Err(_) if s.live.as_ref().is_none_or(|live| live.id != id) => {}
                    Err(error) => s.cancel_live(Some(error), tx),
                });
            }
        }
        self.publish_dock();
    }

    /// Takes a still portrait without the mouse pointer.
    pub fn take_snapshot(&mut self) {
        let Some(live) = self.live.as_mut().filter(|live| live.phase == Phase::Ready) else {
            return;
        };
        live.phase = Phase::Saving;
        let (id, hwnd, crop) = (live.id, live.hwnd, live.crop);
        let (data_dir, character) = (self.data_dir.clone(), live.character.clone());
        let take = move || {
            let side = archive::PORTRAIT_SIZE as u32;
            let frame = Grabber::open(hwnd)?.grab(Some(crop), side, side)?;
            archive::save_portrait(&data_dir, &character, &png(&frame.pixels)?, "png")
        };
        self.in_background(take, move |s, saved, tx| match saved {
            Ok(file) => s.finish_live(id, file.display().to_string(), false, tx),
            Err(_) if s.live.as_ref().is_none_or(|live| live.id != id) => {}
            Err(error) => s.cancel_live(Some(error), tx),
        });
    }

    fn finish_live(&mut self, id: u64, image: String, is_loop: bool, tx: &mut Tx) {
        let Some(live) = self.live.as_ref().filter(|live| live.id == id) else {
            /* Cancelled in the meantime: nothing of it may stay behind. */
            return self.delete_unused(vec![image], |_, _, _| {});
        };
        let (character, place) = (live.character.clone(), live.place);
        let message = match (place, is_loop) {
            (Place::Dock, false) => "Portrait and DNA saved.",
            _ => "Live CK3 portrait added.",
        };
        self.add_portrait(&character, image, true, message, tx, move |s, saved, tx| {
            if saved && place == Place::Dock {
                s.note_draft_portrait();
            }
            if s.live.as_ref().is_none_or(|live| live.id != id) {
                return;
            }
            if !saved {
                let error = "The portrait could not be added to the archive.";
                return s.cancel_live(Some(error.into()), tx);
            }
            s.show_status(Status::Saved);
            s.release_live();
            match place {
                Place::Window => s.dialog = None,
                Place::Dock => s.dock_portrait_saved(),
            }
        });
    }

    fn release_live(&mut self) {
        if let Some(shortcut) = self.live.take().and_then(|live| live.shortcut) {
            let _ = self.app.unregister_shortcut(shortcut);
        }
    }

    /// Ends the capture without a portrait, because of an error or because the user wants it.
    pub fn cancel_live(&mut self, error: Option<String>, tx: &mut Tx) {
        let Some(live) = &self.live else { return };
        let place = live.place;
        self.show_status(error.clone().map_or(Status::Hidden, Status::Failed));
        self.release_live();
        match (place, error) {
            (Place::Window, error) => {
                if matches!(self.dialog, Some(Dialog::Capture(_))) {
                    self.dialog = None;
                }
                if let Some(error) = error {
                    self.inform(error, tx);
                }
            }
            (Place::Dock, Some(error)) => self.dock_capture_failed(error),
            (Place::Dock, None) => {}
        }
    }

    /// Says how the recording is going, over the game that covers the gallery. The dock shows
    /// this itself.
    fn show_status(&mut self, status: Status) {
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.place == Place::Window)
        {
            self.hud.show(status);
        }
    }
}

/// What the display over the game says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Hidden,
    Starting,
    Armed,
    Recording { since: u64, until: u64 },
    Searching { until: u64 },
    Saving,
    Saved,
    Failed(String),
}
