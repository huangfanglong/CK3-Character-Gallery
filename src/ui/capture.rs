//! The window for recording a portrait of the game.

use capture::geometry::{Area, Corner, Crop, Point, Size};
use capture::settings::MAX_DURATION;
use rune::{
    Align, Color, Cx, El, Key, Phase as DragPhase, Side, SurfaceFit, TextEdit, Tx, col, el, row,
    text, text_input,
};

use super::crop::thirds;
use super::dialogs::intro;
use super::icons::*;
use super::theme::*;
use super::widgets::{close_button, danger_button, outline_button, pressable};
use super::{Metrics, popover, tall_sheet};
use crate::capture_window::{CaptureWindow, Choice, Grip, Stage};
use crate::gallery::{Dialog, Gallery};
use crate::hud::clock;
use crate::live::{HOTKEYS, LiveCapture, Phase};

const VIEW: (f32, f32) = (640.0, 360.0);
const PANEL: f32 = 172.0;
const HANDLE: f32 = 12.0;

pub fn view(s: &Gallery, window: &CaptureWindow, metrics: &Metrics, cx: &mut Cx<Gallery>) -> El {
    let live = s
        .live
        .as_ref()
        .filter(|_| matches!(window.stage, Stage::Framing));
    let name = s
        .character(&window.character)
        .map_or("portrait", |c| c.name.as_str());
    let copy = "Capture the visible CK3 window. Keep it unobscured; borderless or windowed mode is recommended.";
    let busy = live.is_some_and(|live| !matches!(live.phase, Phase::Opening | Phase::Ready));
    let content = match (&window.stage, live) {
        (Stage::Framing, Some(live)) => col()
            .w_full()
            .child(workspace(window, live))
            .child(precision(window, live.phase == Phase::Ready)),
        (Stage::Choosing, _) if !window.choices.is_empty() => games(&window.choices),
        _ => row()
            .w_full()
            .min_h(180.0)
            .center()
            .child(small("No CK3 window available.")),
    };
    let finish =
        |label: &str| danger_button("capture-stop", label, |s, tx| s.press_capture_hotkey(tx));
    let action = match (&window.stage, live.map(|live| live.phase)) {
        (Stage::Choosing, _) if window.choices.is_empty() || window.problem.is_some() => {
            Some(outline_button("capture-refresh", "Refresh", |s, _| {
                s.look_for_games()
            }))
        }
        (_, Some(Phase::Recording { .. })) => Some(finish("Stop recording")),
        (
            _,
            Some(Phase::Searching {
                finishing: false, ..
            }),
        ) => Some(finish("Finish now")),
        _ => None,
    };
    let foot = row()
        .w_full()
        .mt(14.0)
        .gap(8.0)
        .items_center()
        .child(
            small(&status(s, window, live, cx))
                .key("capture-status")
                .role("status")
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(outline_button("dialog-cancel", "Cancel", |s, tx| {
            s.close_dialog(tx)
        }))
        .children(action);
    let close = el()
        .pin(None, Some(20.0), Some(20.0), None)
        .child(close_button(|s, tx| s.close_dialog(tx)));
    let title = intro(
        "LIVE CK3 PORTRAIT",
        &format!("Capture {name}"),
        Some(copy.into()),
    );
    let content = [
        close,
        title,
        el().h(23.0),
        hotkey_row(window, live.is_some()),
        seconds_row(window, busy),
        el().h(14.0),
        content,
        foot,
    ];
    tall_sheet(980.0, 24.0, metrics, content)
}

fn small(words: &str) -> El {
    text(words)
        .font(font(CAPTION, 400.0).lh(16.5))
        .color(rgb(0x777886))
}

fn status(
    s: &Gallery,
    window: &CaptureWindow,
    live: Option<&LiveCapture>,
    cx: &mut Cx<Gallery>,
) -> String {
    let hotkey = HOTKEYS[window.hotkey];
    let now = cx.unix_ms();
    match (&window.stage, live.map(|live| live.phase)) {
        (Stage::Looking, _) => "Looking for an open Crusader Kings III window.".into(),
        (Stage::Choosing, _) if window.problem.is_some() => {
            window.problem.clone().unwrap_or_default()
        }
        (Stage::Choosing, _) if window.choices.is_empty() => "No visible Crusader Kings III window was found. Start CK3 in borderless or windowed mode, then refresh.".into(),
        (Stage::Choosing, _) => {
            "Choose the visible Crusader Kings III window to capture.".into()
        }
        (_, None | Some(Phase::Opening)) => "Opening the selected CK3 window.".into(),
        (_, Some(Phase::Ready)) => {
            format!("Frame the portrait, then press {hotkey} in CK3 to start recording.")
        }
        (_, Some(Phase::Starting)) => "Starting the high-quality video encoder.".into(),
        (_, Some(Phase::Recording { since })) => {
            cx.wake_at_unix(now - now.rem_euclid(250) + 250);
            let limit = MAX_DURATION.as_millis() as i64;
            let taken = clock((now - since as i64).min(limit));
            format!("Recording {taken} / {}. Press {hotkey} in CK3 to stop.", clock(limit))
        }
        (_, Some(Phase::Searching { finishing: true, .. })) => "Preparing smooth loop...".into(),
        (_, Some(Phase::Searching { .. })) => {
            let seconds = s.settings.loop_search_seconds;
            let unit = if seconds == 1 { "second" } else { "seconds" };
            format!("Finding a smooth loop... up to {seconds} {unit}. Press {hotkey} again to finish now.")
        }
        (_, Some(Phase::Saving)) => "Encoding and saving the live portrait.".into(),
    }
}

fn option_row(label: &str) -> El {
    row()
        .w_full()
        .py(10.0)
        .gap(14.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(small(label))
}

fn hotkey_row(window: &CaptureWindow, locked: bool) -> El {
    let change = |s: &mut Gallery, change: &dyn Fn(&mut CaptureWindow)| {
        if let Some(Dialog::Capture(window)) = &mut s.dialog {
            change(window);
        }
    };
    let chosen = HOTKEYS[window.hotkey];
    let button = row()
        .w(174.0)
        .h(32.0)
        .px(9.0)
        .items_center()
        .justify_between()
        .radius(9.0);
    let label = format!("Recording hotkey: {chosen}");
    let (open, current) = (window.choosing_hotkey, format!("hotkey-{}", window.hotkey));
    let field = pressable(button, "capture-hotkey", label, move |s, tx| {
        change(s, &|window| window.choosing_hotkey = !open);
        if !open {
            tx.focus(current.as_str(), tx.by_keys());
        }
    })
    .expanded(window.choosing_hotkey)
    .disabled(locked)
    .opacity(if locked { 0.62 } else { 1.0 })
    .fill(Color::WHITE)
    .border(1.0, line_bright())
    .child(
        text(chosen)
            .font(font(CAPTION, 400.0))
            .color(ink())
            .a11y_hidden(),
    )
    .child(icon(&CHEVRON, 13.0, muted()));
    let list = window.choosing_hotkey.then(|| {
        let rows = HOTKEYS.iter().enumerate().map(|(index, name)| {
            let row = row().w_full().h(32.0).px(9.0).items_center().radius(8.0);
            pressable(row, format!("hotkey-{index}"), *name, move |s, tx| {
                change(s, &|window| {
                    window.hotkey = index;
                    window.choosing_hotkey = false;
                });
                tx.focus("capture-hotkey", false);
            })
            .role("option")
            .checked(index == window.hotkey)
            .hover_fill(rgb(0xeeecf5))
            .child(
                text(*name)
                    .font(font(BODY, 400.0))
                    .color(ink())
                    .a11y_hidden(),
            )
        });
        /* The field below it would shine through. */
        popover(174.0, 12.0)
            .fill(rgb(0xf9f9fc))
            .role("listbox")
            .focus_group()
            .padding(5.0)
            .anchored("capture-hotkey", Side::Bottom, Align::End, 5.0)
            .children(rows)
    });
    option_row("RECORDING HOTKEY").child(field).children(list)
}

/// A field for a whole number with buttons to raise and lower it.
fn number_field(
    key: &str,
    label: &str,
    edit: &TextEdit,
    locked: bool,
    edited: impl for<'a> Fn(&'a mut CaptureWindow) -> &'a mut TextEdit + 'static,
    step: impl Fn(&mut Gallery, i32, bool, &mut Tx) + Clone + 'static,
) -> El {
    let arrow = |up: bool| {
        let step = step.clone();
        let label = format!("{} {label}", if up { "Increase" } else { "Decrease" });
        let turned = if up { std::f32::consts::PI } else { 0.0 };
        pressable(
            row().w(22.0).grow(1.0).center(),
            format!("{key}-{}", if up { "up" } else { "down" }),
            label,
            move |s, tx| step(s, if up { 1 } else { -1 }, true, tx),
        )
        .disabled(locked)
        .hover_fill(accent_soft())
        .child(icon(&CHEVRON, 11.0, rgb(0x777886)).rotate(turned))
    };
    let (typed, left) = (step.clone(), step.clone());
    let field = text_input(edit, font(CAPTION, 400.0))
        .key(key.to_owned())
        .label(label)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(8.0)
        .align_y(Align::Center)
        .no_focus_ring()
        .color(ink())
        .selection_color(selected_text())
        .max_len(5)
        .read_only(locked)
        .on_edit_opt(move |s: &mut Gallery| match &mut s.dialog {
            Some(Dialog::Capture(window)) => Some(edited(window)),
            _ => None,
        })
        .on_input_change(move |s: &mut Gallery, tx| typed(s, 0, false, tx))
        .on_submit(|_: &mut Gallery, tx| tx.blur())
        .on_focus_change(move |s: &mut Gallery, focused, tx| {
            if !focused {
                left(s, 0, true, tx);
            }
        });
    row()
        .h(36.0)
        .radius(9.0)
        .fill(Color::WHITE)
        .border(1.0, line_bright())
        .focus_within_ring(1.0, 0.0, accent())
        .opacity(if locked { 0.62 } else { 1.0 })
        .child(field)
        .child(col().h_full().child(arrow(true)).child(arrow(false)))
}

fn seconds_row(window: &CaptureWindow, locked: bool) -> El {
    let field = number_field(
        "capture-seconds",
        "smooth loop search",
        &window.seconds,
        locked,
        |window| &mut window.seconds,
        |s, step, done, tx| s.type_loop_seconds(step, done, tx),
    );
    option_row("SMOOTH LOOP SEARCH").child(
        row()
            .gap(8.0)
            .items_center()
            .child(field.w(84.0))
            .child(small("SECONDS")),
    )
}

fn games(choices: &[Choice]) -> El {
    let games = choices.iter().enumerate().map(|(index, choice)| {
        let hwnd = choice.window.hwnd;
        let title = choice.window.title.as_str();
        let card = col().w_full().padding(8.0).gap(8.0).radius(12.0);
        pressable(card, format!("capture-game-{index}"), title, move |s, _| {
            s.choose_game(hwnd)
        })
        .fill(Color::WHITE)
        .border(1.0, line_bright())
        .hover_border(rgb(0x9a8deb))
        .hover_fill(accent_soft())
        .child(
            el().w_full()
                .aspect_ratio(16.0 / 9.0)
                .radius(7.0)
                .fill(rgb(0x080b09))
                .pixels_fit(&choice.picture, SurfaceFit::Fill),
        )
        .child(
            text(title)
                .font(font(CONTROL, 400.0))
                .color(rgb(0x62636f))
                .truncate(),
        )
    });
    el().w_full()
        .min_h(180.0)
        .auto_fit_columns(190.0)
        .gaps(10.0, 10.0)
        .children(games)
}

/// The preview with the frame on it, and beside it what will be recorded.
fn workspace(window: &CaptureWindow, live: &LiveCapture) -> El {
    let ready = live.phase == Phase::Ready;
    let recorded = live.recorded();
    let output = el()
        .size(PANEL, PANEL)
        .radius(8.0)
        .fill(rgb(0x080b09))
        .border(1.0, line_bright());
    let output = match recorded {
        Some(frame) => {
            let picture = rune::Pixels::from_rgba(frame.width, frame.height, frame.pixels.clone());
            output.pixels_fit(&picture, SurfaceFit::Fill)
        }
        None => output
            .clip_rounded(8.0)
            .child(cut_out(window, live.crop, live.picture)),
    };
    let panel = col()
        .w(PANEL + 18.0)
        .pl(18.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], line())
        .child(super::widgets::eyebrow("RECORDED OUTPUT", rgb(0x8174d8)))
        .child(
            output
                .role("image")
                .label("Live preview of the 450 by 450 recorded portrait"),
        )
        .child(small("450 × 450 video").align(Align::End));
    let tool = |key: &str, label: &str, press: super::widgets::Press| {
        outline_button(key, label, press)
            .min_h(32.0)
            .px(10.0)
            .disabled(!ready)
            .opacity(if ready { 1.0 } else { 0.42 })
    };
    let draw = if window.drawing {
        "Cancel drawing"
    } else {
        "Draw new frame"
    };
    let tools = row()
        .w(VIEW.0)
        .mt(10.0)
        .gap(7.0)
        .items_center()
        .child(
            tool("capture-draw", draw, |s, _| {
                if let Some(Dialog::Capture(window)) = &mut s.dialog {
                    window.drawing = !window.drawing;
                }
            })
            .checked(window.drawing),
        )
        .child(tool("capture-center", "Center", |s, tx| {
            s.change_frame(Crop::centered, tx)
        }))
        .child(tool("capture-reset", "Reset", |s, tx| {
            s.change_frame(|_, picture| Crop::largest(picture), tx);
        }))
        .child(el().grow(1.0))
        .child(small("Drag frame to move · corners to resize"));
    row()
        .w_full()
        .gap(18.0)
        .items_start()
        .child(
            col()
                .grow(1.0)
                .items_center()
                .child(stage(window, live, ready))
                .child(tools),
        )
        .child(panel)
}

/// The part of the preview inside the frame, enlarged to the size of the output.
fn cut_out(window: &CaptureWindow, crop: Crop, picture: Size) -> El {
    let scale = PANEL / crop.size.max(1) as f32;
    el().absolute(-crop.x as f32 * scale, -crop.y as f32 * scale)
        .size(picture.width as f32 * scale, picture.height as f32 * scale)
        .pixels_fit(&window.preview, SurfaceFit::Stretch)
}

/// What the pointer takes hold of at a place in the view.
fn grip_at(x: f32, y: f32, frame: Area) -> Option<Grip> {
    let (left, top) = (frame.x as f32, frame.y as f32);
    let (right, bottom) = (left + frame.width as f32, top + frame.height as f32);
    let near = |a: f32, b: f32| (a - b).abs() <= 16.0;
    let corner = match (near(x, left), near(x, right), near(y, top), near(y, bottom)) {
        (true, _, true, _) => Some(Corner::TopLeft),
        (_, true, true, _) => Some(Corner::TopRight),
        (_, true, _, true) => Some(Corner::BottomRight),
        (true, _, _, true) => Some(Corner::BottomLeft),
        _ => None,
    };
    let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
    corner.map(Grip::Resize).or(inside.then_some(Grip::Move))
}

fn stage(window: &CaptureWindow, live: &LiveCapture, ready: bool) -> El {
    let picture = live.picture;
    let shown = Area::of_picture(VIEW.0.into(), VIEW.1.into(), picture);
    let frame = live.crop.in_view(shown, picture);
    /* From the view to the pixels of the game. */
    let scale = if shown.width > 0.0 {
        f64::from(picture.width) / shown.width
    } else {
        1.0
    };
    let in_game = move |x: f32, y: f32| Point {
        x: (f64::from(x) - shown.x) * scale,
        y: (f64::from(y) - shown.y) * scale,
    };
    let stage = el()
        .key("capture-stage")
        .size(VIEW.0, VIEW.1)
        .clip_soft(0.0)
        .fill(rgb(0x080b09))
        .border(1.0, rgb(0x637168))
        .pixels_fit(&window.preview, SurfaceFit::Fit)
        .on_drag(move |s: &mut Gallery, drag, tx| {
            tx.instant();
            let to = in_game(drag.x, drag.y);
            if drag.phase == DragPhase::Down {
                s.grab_frame(grip_at(drag.x, drag.y, frame), to);
                return tx.focus("capture-frame", false);
            }
            let near = (!tx.mods().alt).then_some(7.0 * scale);
            s.drag_frame(to, near, drag.phase == DragPhase::Up, tx);
        });
    if live.phase == Phase::Opening {
        return stage;
    }
    let (x, y, size) = (frame.x as f32, frame.y as f32, frame.width as f32);
    let shade = |x: f32, y: f32, w: f32, h: f32| {
        el().absolute(x, y)
            .size(w.max(0.0), h.max(0.0))
            .fill(rgba(0x020503, 0.42))
            .inert()
    };
    let handle = |x: f32, y: f32| {
        el().absolute(x - HANDLE / 2.0, y - HANDLE / 2.0)
            .size(HANDLE, HANDLE)
            .radius(3.0)
            .fill(accent())
            .border(2.0, Color::WHITE)
            .box_shadow(shadow(1.0, 4.0, rgba(0x000000, 0.55)))
            .inert()
    };
    let selection = el()
        .key("capture-frame")
        .role("group")
        .label("Portrait recording frame. Drag to move, use corner handles to resize, or use arrow keys to nudge.")
        .focusable(ready)
        .absolute(x, y)
        .size(size, size)
        .border(2.0, rgb(0x9a8deb))
        .cursor(if window.drawing { rune::Cursor::Default } else { rune::Cursor::Move })
        .on_key(nudge)
        .children(thirds(size, size, rgba(0xffffff, 0.22)));
    let stage = stage
        .child(shade(0.0, 0.0, VIEW.0, y))
        .child(shade(0.0, y + size, VIEW.0, VIEW.1 - y - size))
        .child(shade(0.0, y, x, size))
        .child(shade(x + size, y, VIEW.0 - x - size, size))
        .child(selection);
    if !ready {
        return stage;
    }
    stage
        .child(handle(x, y))
        .child(handle(x + size, y))
        .child(handle(x + size, y + size))
        .child(handle(x, y + size))
}

fn nudge(s: &mut Gallery, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let step = if event.mods.shift { 10.0 } else { 1.0 };
    let (right, down, grow) = match &event.key {
        Key::Left => (-step, 0.0, 0.0),
        Key::Right => (step, 0.0, 0.0),
        Key::Up => (0.0, -step, 0.0),
        Key::Down => (0.0, step, 0.0),
        Key::Text(sign) if sign == "+" || sign == "=" => (0.0, 0.0, step * 2.0),
        Key::Text(sign) if sign == "-" || sign == "_" => (0.0, 0.0, -step * 2.0),
        _ => return false,
    };
    tx.instant();
    s.change_frame(
        |crop, picture| {
            if grow == 0.0 {
                crop.moved(right, down, picture)
            } else {
                crop.resized_from_center(grow, picture, Crop::min_size(picture))
            }
        },
        tx,
    );
    true
}

fn precision(window: &CaptureWindow, ready: bool) -> El {
    let label = "Precision controls";
    let head = pressable(
        row().py(9.0).gap(6.0).items_center(),
        "precision",
        label,
        |s, _| {
            if let Some(Dialog::Capture(window)) = &mut s.dialog {
                window.precision = !window.precision;
            }
        },
    )
    .expanded(window.precision)
    .child(
        icon(&CHEVRON, 12.0, rgb(0x777886)).rotate(if window.precision {
            0.0
        } else {
            -std::f32::consts::FRAC_PI_2
        }),
    )
    .child(small("PRECISION CONTROLS").a11y_hidden());
    let fields = window.precision.then(|| {
        let field = |index: usize, name: &'static str, label: &'static str| {
            col()
                .w(120.0)
                .gap(5.0)
                .child(small(name))
                .child(number_field(
                    ["capture-x", "capture-y", "capture-size"][index],
                    label,
                    &window.fields[index],
                    !ready,
                    move |window| &mut window.fields[index],
                    move |s, step, done, tx| {
                        s.type_frame_field(index, step, tx);
                        if done {
                            s.show_frame_fields();
                        }
                    },
                ))
        };
        row()
            .w_full()
            .gap(10.0)
            .pb(11.0)
            .items_end()
            .child(field(0, "X", "X"))
            .child(field(1, "Y", "Y"))
            .child(field(2, "SIZE", "size"))
            .child(el().grow(1.0))
            .child(small("Arrow keys: 1 px · Shift: 10 px · +/-: resize"))
    });
    col()
        .w_full()
        .mt(12.0)
        .border_sides([1.0, 0.0, 1.0, 0.0], line())
        .child(head)
        .children(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_easier_to_hit_than_the_inside() {
        let frame = Area {
            x: 100.0,
            y: 50.0,
            width: 200.0,
            height: 200.0,
        };
        assert_eq!(grip_at(200.0, 150.0, frame), Some(Grip::Move));
        assert_eq!(
            grip_at(110.0, 60.0, frame),
            Some(Grip::Resize(Corner::TopLeft))
        );
        assert_eq!(
            grip_at(310.0, 255.0, frame),
            Some(Grip::Resize(Corner::BottomRight))
        );
        assert_eq!(
            grip_at(90.0, 245.0, frame),
            Some(Grip::Resize(Corner::BottomLeft))
        );
        assert_eq!(grip_at(20.0, 20.0, frame), None);
    }
}
