//! The state of the gallery's window for recording a portrait of the game.

use capture::geometry::{Corner, Crop, Point};
use capture::{Frame, GameWindow, Grabber, game_windows};
use rune::{Pixels, TextEdit, Tx};

use crate::gallery::{Dialog, Gallery};
use crate::live::{Phase, Place};

/// A window of the game to choose from.
pub struct Choice {
    pub window: GameWindow,
    pub picture: Pixels,
}

pub enum Stage {
    Looking,
    /// The user chooses one of the windows, if there are any.
    Choosing,
    /// A window is chosen. The rest is in [`crate::live::LiveCapture`].
    Framing,
}

/// What the pointer does with the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Move,
    Resize(Corner),
    Draw,
}

pub struct CaptureWindow {
    pub character: String,
    pub stage: Stage,
    pub choices: Vec<Choice>,
    /// Why the window that was chosen last could not be used.
    pub problem: Option<String>,
    pub hotkey: usize,
    pub choosing_hotkey: bool,
    pub seconds: TextEdit,
    pub precision: bool,
    pub drawing: bool,
    /// X, Y and size of the frame, as text to edit.
    pub fields: [TextEdit; 3],
    pub preview: Pixels,
    /// Where the pointer took hold of the frame, and where the frame was then.
    grip: Option<(Grip, Point, Crop)>,
}

impl CaptureWindow {
    pub fn new(character: String, seconds: u32) -> CaptureWindow {
        CaptureWindow {
            character,
            stage: Stage::Looking,
            choices: Vec::new(),
            problem: None,
            hotkey: 0,
            choosing_hotkey: false,
            seconds: TextEdit::new(seconds.to_string()),
            precision: false,
            drawing: false,
            fields: Default::default(),
            preview: Pixels::new(),
            grip: None,
        }
    }

    /// Shows a new picture of the game.
    pub fn show(&mut self, frame: &Frame) {
        self.preview
            .set(frame.width, frame.height, frame.pixels.clone());
    }

    fn show_crop(&mut self, crop: Crop) {
        for (field, value) in self.fields.iter_mut().zip([crop.x, crop.y, crop.size]) {
            if !field.focused {
                field.replace_text(value.to_string());
            }
        }
    }
}

impl Gallery {
    pub fn open_capture(&mut self, tx: &mut Tx) {
        let Some(character) = self.selected_character().map(|c| c.id.clone()) else {
            return;
        };
        if self.is_sample() || self.live.is_some() {
            return;
        }
        if !self.has_room_for_portrait(&character) {
            let full = crate::gallery::portraits_full();
            return self.inform(full, tx);
        }
        let window = CaptureWindow::new(character, self.settings.loop_search_seconds);
        self.dialog = Some(Dialog::Capture(Box::new(window)));
        self.look_for_games();
    }

    pub fn look_for_games(&mut self) {
        let Some(Dialog::Capture(window)) = &mut self.dialog else {
            return;
        };
        window.stage = Stage::Looking;
        let look = || {
            let small = |window: &GameWindow| {
                let mut grabber = Grabber::open(window.hwnd).ok()?;
                let size = grabber.size();
                let height = (320 * size.height / size.width.max(1)).max(1);
                grabber.grab(None, 320, height).ok()
            };
            let windows = game_windows();
            windows
                .into_iter()
                .map(|window| (small(&window), window))
                .collect::<Vec<_>>()
        };
        self.in_background(look, |s, found, tx| {
            let Some(Dialog::Capture(window)) = &mut s.dialog else {
                return;
            };
            if !matches!(window.stage, Stage::Looking) {
                return;
            }
            let choices = found.into_iter().map(|(frame, window)| {
                let picture = Pixels::new();
                if let Some(frame) = frame {
                    picture.set(frame.width, frame.height, frame.pixels);
                }
                Choice { window, picture }
            });
            window.choices = choices.collect();
            window.problem = None;
            window.stage = Stage::Choosing;
            tx.focus("capture-game-0", false);
        });
    }

    pub fn choose_game(&mut self, hwnd: isize) {
        let Some(Dialog::Capture(window)) = &mut self.dialog else {
            return;
        };
        window.choosing_hotkey = false;
        let (character, hotkey) = (window.character.clone(), window.hotkey);
        let started = self.start_live(Place::Window, &character, hwnd, None, hotkey);
        match started {
            Ok(()) => {
                if let Some(Dialog::Capture(window)) = &mut self.dialog {
                    (window.stage, window.problem) = (Stage::Framing, None);
                }
            }
            Err(error) => self.choose_another_game(error),
        }
    }

    /// Goes back to the list of windows and says why.
    pub fn choose_another_game(&mut self, problem: String) {
        if let Some(Dialog::Capture(window)) = &mut self.dialog {
            (window.stage, window.problem) = (Stage::Choosing, Some(problem));
        }
    }

    /// Closes the window and everything it started.
    pub fn close_capture(&mut self, tx: &mut Tx) {
        self.dialog = None;
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.place == Place::Window)
        {
            self.cancel_live(None, tx);
        }
    }

    /// The pointer went down in the picture at `at`, given in pixels of the game.
    pub fn grab_frame(&mut self, grip: Option<Grip>, at: Point) {
        let Some(crop) = self.live.as_ref().map(|live| live.crop) else {
            return;
        };
        if let Some(Dialog::Capture(window)) = &mut self.dialog {
            let grip = if window.drawing {
                Some(Grip::Draw)
            } else {
                grip
            };
            window.grip = grip.map(|grip| (grip, at, crop));
        }
    }

    /// `near` is how close to a guide line the frame snaps to it, in pixels of the game.
    pub fn drag_frame(&mut self, to: Point, near: Option<f64>, done: bool, tx: &mut Tx) {
        let Some(live) = self.live.as_ref().filter(|live| live.phase == Phase::Ready) else {
            return;
        };
        let Some(Dialog::Capture(window)) = &mut self.dialog else {
            return;
        };
        let Some((grip, from, crop)) = window.grip else {
            return;
        };
        let picture = live.picture;
        let least = Crop::min_size(picture);
        let moved = match grip {
            Grip::Move => {
                let moved = crop.moved(to.x - from.x, to.y - from.y, picture);
                near.map_or(moved, |near| moved.snapped(picture, near))
            }
            Grip::Resize(corner) => crop.resized(corner, to, picture, least),
            Grip::Draw => {
                let size = (to.x - from.x).abs().min((to.y - from.y).abs());
                if size < f64::from(least) {
                    live.crop
                } else {
                    let (x, y) = (from.x.min(to.x), from.y.min(to.y));
                    Crop {
                        x: x as i32,
                        y: y as i32,
                        size: size as i32,
                    }
                    .clamped(picture)
                }
            }
        };
        if done {
            window.grip = None;
            window.drawing = false;
        }
        window.show_crop(moved);
        self.set_live_crop(moved, done, tx);
    }

    /// Moves or resizes the frame with the keyboard or one of the buttons.
    pub fn change_frame(
        &mut self,
        change: impl FnOnce(Crop, capture::geometry::Size) -> Crop,
        tx: &mut Tx,
    ) {
        let Some(live) = &self.live else { return };
        let crop = change(live.crop, live.picture);
        self.set_live_crop(crop, true, tx);
        self.show_frame_fields();
    }

    pub fn show_frame_fields(&mut self) {
        let Some(crop) = self.live.as_ref().map(|live| live.crop) else {
            return;
        };
        if let Some(Dialog::Capture(window)) = &mut self.dialog {
            window.show_crop(crop);
        }
    }

    /// Takes over a typed X, Y or size.
    pub fn type_frame_field(&mut self, field: usize, step: i32, tx: &mut Tx) {
        let Some(Dialog::Capture(window)) = &mut self.dialog else {
            return;
        };
        let Ok(value) = window.fields[field].text.trim().parse::<i32>() else {
            return;
        };
        if step != 0 {
            window.fields[field].replace_text((value + step).to_string());
        }
        let value = value + step;
        self.change_frame(
            |mut crop, picture| {
                match field {
                    0 => crop.x = value,
                    1 => crop.y = value,
                    _ => crop.size = value.max(Crop::min_size(picture)),
                }
                crop
            },
            tx,
        );
    }

    /// Takes over the typed time for finding a smooth loop.
    pub fn type_loop_seconds(&mut self, step: i32, done: bool, tx: &mut Tx) {
        let typed = match &self.dialog {
            Some(Dialog::Capture(window)) => window.seconds.text.trim().parse::<f64>(),
            _ => return,
        };
        let seconds = typed.unwrap_or(0.0) + f64::from(step);
        let seconds = capture::settings::loop_search_seconds(seconds);
        self.set_loop_seconds(seconds, tx);
        if let (Some(Dialog::Capture(window)), true) = (&mut self.dialog, done || step != 0) {
            window.seconds.replace_text(seconds.to_string());
        }
    }

    pub fn set_loop_seconds(&mut self, seconds: u32, tx: &mut Tx) {
        if seconds != self.settings.loop_search_seconds {
            self.change_settings(tx, |settings| settings.loop_search_seconds = seconds);
        }
    }
}
