//! Placing a picture in the square its portrait will show.

use rune::{Align, El, Phase as DragPhase, SurfaceFit, col, el, row, text};

use super::dialogs::{corner_close, intro};
use super::icons::CHECK;
use super::theme::*;
use super::widgets::{outline_button, primary_button_with};
use super::{Metrics, tall_sheet, tallest_sheet};
use crate::gallery::{CropSession, Dialog, Gallery, STAGE};

fn change(s: &mut Gallery, change: impl FnOnce(&mut CropSession)) {
    if let Some(Dialog::Crop(session)) = &mut s.dialog {
        change(session);
    }
}

/// Lines at each third, to help place a face.
pub fn thirds(width: f32, height: f32, color: rune::Color) -> Vec<El> {
    let line = |x: f32, y: f32, w: f32, h: f32| el().absolute(x, y).size(w, h).fill(color).inert();
    vec![
        line(width / 3.0, 0.0, 1.0, height),
        line(width * 2.0 / 3.0, 0.0, 1.0, height),
        line(0.0, height / 3.0, width, 1.0),
        line(0.0, height * 2.0 / 3.0, width, 1.0),
    ]
}

/// How much room the dialog needs besides its square.
const REST: f32 = 272.0;

pub fn view(session: &CropSession, metrics: &Metrics) -> El {
    /* In a small window the square is smaller, so that the slider below it is in view as well. */
    let side = (tallest_sheet(metrics) - REST).clamp(240.0, STAGE);
    let scale = side / STAGE;
    let (width, height) = session.shown_size();
    let picture = el()
        .key("crop-picture")
        .absolute(session.offset[0] * scale, session.offset[1] * scale)
        .size(width * scale, height * scale)
        .pixels_fit(&session.preview, SurfaceFit::Fill)
        .role("image")
        .label("Portrait crop preview");
    let stage = el()
        .key("crop-stage")
        .size(side, side)
        .clip_soft(0.0)
        .fill(rgb(0x0b0e0c))
        .cursor(rune::Cursor::Grab)
        .on_drag(move |s: &mut Gallery, drag, tx| {
            tx.instant();
            match drag.phase {
                DragPhase::Down => change(s, CropSession::grab),
                _ => {
                    let (dx, dy) = (drag.x - drag.start_x, drag.y - drag.start_y);
                    change(s, |session| session.drag(dx / scale, dy / scale));
                }
            }
        })
        .on_wheel(|s: &mut Gallery, wheel, tx| {
            if wheel.dy == 0.0 {
                return false;
            }
            tx.instant();
            /* One step of the wheel is ten percent, away from the user is closer. */
            let step = if wheel.dy > 0.0 { 0.1 } else { -0.1 };
            change(s, |session| session.zoom_to(session.zoom + step));
            true
        })
        .child(picture)
        .children(thirds(side, side, rgba(0xefe5d2, 0.28)))
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .border(2.0, rgba(0x9a8deb, 0.85))
                .inert(),
        );
    let small = |words: String| text(words).font(font(CAPTION, 400.0)).color(rgb(0x777886));
    let controls = row()
        .w(STAGE)
        .mt(12.0)
        .gap(14.0)
        .items_center()
        .child(outline_button("crop-reset", "Reset", |s, _| {
            change(s, CropSession::reset)
        }))
        .child(small("ZOOM".into()))
        .child(slider(session.zoom))
        .child(
            small(format!("{:.0}%", session.zoom * 100.0))
                .w(42.0)
                .align(Align::End),
        );
    let saving = session.saving;
    let words = if saving {
        "Processing portrait"
    } else {
        "Use portrait"
    };
    let save = primary_button_with("dialog-confirm", words, &CHECK, |s, tx| s.save_crop(tx))
        .default_button()
        .disabled(saving)
        .opacity(if saving { 0.42 } else { 1.0 });
    let foot = row()
        .w(STAGE)
        .gap(8.0)
        .items_center()
        .child(small(session.output()).grow(1.0))
        .child(outline_button("dialog-cancel", "Cancel", |s, tx| {
            s.close_dialog(tx)
        }))
        .child(save);
    let copy = "Drag the image to position it inside the square. Use the slider or mouse wheel to zoom before adding it to the selected character.";
    let title = intro(
        "ADJUST IMAGE POSITION",
        "Compose the portrait",
        Some(copy.into()),
    );
    let work = col()
        .w_full()
        .mt(23.0)
        .mb(12.0)
        .items_center()
        .child(stage)
        .child(controls);
    let foot = row().w_full().justify_center().child(foot);
    tall_sheet(620.0, 24.0, metrics, [corner_close(), title], [work], foot)
}

fn slider(zoom: f32) -> El {
    const WIDTH: f32 = 236.0;
    const KNOB: f32 = 16.0;
    let at = (zoom - 1.0) / 2.0;
    let set = |s: &mut Gallery, at: f32| {
        change(s, |session| {
            session.zoom_to(((1.0 + at.clamp(0.0, 1.0) * 2.0) * 100.0).round() / 100.0);
        });
    };
    /* It has the keyboard first, or Enter would press the cross and discard everything. */
    el().key("crop-zoom")
        .role("slider")
        .label("Zoom")
        .range_value(f64::from(zoom * 100.0), 100.0, 300.0)
        .focusable(true)
        .autofocus()
        .size(WIDTH, 20.0)
        .on_drag(move |s: &mut Gallery, drag, tx| {
            if drag.phase != DragPhase::Up {
                tx.instant();
                set(s, (drag.x - KNOB / 2.0) / (WIDTH - KNOB));
            }
        })
        .on_key(move |s: &mut Gallery, event, tx| {
            let step = match event.key {
                rune::Key::Left | rune::Key::Down => -0.05,
                rune::Key::Right | rune::Key::Up => 0.05,
                _ => return false,
            };
            tx.instant();
            change(s, |session| session.zoom_to(session.zoom + step));
            true
        })
        .child(
            el().absolute(0.0, 8.0)
                .size(WIDTH, 4.0)
                .radius(2.0)
                .fill(rgb(0xdcdae4)),
        )
        .child(
            el().absolute(0.0, 8.0)
                .size(at * (WIDTH - KNOB) + KNOB / 2.0, 4.0)
                .radius(2.0)
                .fill(accent()),
        )
        .child(
            el().absolute(at * (WIDTH - KNOB), 2.0)
                .size(KNOB, KNOB)
                .radius(KNOB / 2.0)
                .fill(accent())
                .box_shadow(shadow(1.0, 3.0, rgba(0x1c1d24, 0.3))),
        )
}
