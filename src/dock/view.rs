//! What the dock looks like, and what it does without asking the gallery.

use std::mem::discriminant;
use std::time::Duration;

use archive::DockPosition;
use capture::geometry::{DockPosition as StripPosition, DockStrip};
use rune::{
    Align, AppHandle, Color, Cx, El, Icon, ScrollSpec, TextEdit, Transition, Tx, col, el, row,
    text, text_input,
};
use rune_kit_core::{ScrollBar, ScrollBarStyle};

use super::window::{DOCK_TITLE, let_go_of_keyboard, take_keyboard};
use super::{Applied, Command, DockState, LinkState, Panel};
use crate::gallery::Gallery;
use crate::hud::{clock, pulsing};
use crate::live::Phase;
use crate::ui::icons::*;
use crate::ui::ink::Flow;
use crate::ui::moment::Moment;
use crate::ui::splash::{self, Splash};
use crate::ui::theme::*;
use crate::ui::{aurora, halo};
use crate::windows::settle_overlay;

/// The height of the bar, and of the strip that is left of it while nobody uses it.
const BAR: f32 = 48.0;
const RESTING: f32 = 6.0;
/// The strip is too thin to be found with the pointer, so a little more reacts to it.
const REACH: f32 = 8.0;
/// The height of the round buttons.
const PILL: f32 = 34.0;
const DARK_TEXT: u32 = 0x62636f;
/// How long one sees the drop of a click at least before the dock lights up, in seconds.
const DROP_FIRST: f64 = 0.55;
/// Stands for the end of work that is not done yet.
const STILL_WORKING: f64 = 1e9;

/// The round buttons, which are full of light while they can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    QuickAdd,
    Import,
    Apply,
}

/// A click on a round button, until the dock has lit up for it.
struct Click {
    button: Round,
    splash: Splash,
    /// Whether the gallery did what was asked.
    is_done: bool,
    /// The dock does not light up before.
    light_from: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// The collections, below the bar or below the field of the draft.
    Collections {
        from_draft: bool,
    },
    Menu,
    Help,
}

pub struct DockView {
    gallery: AppHandle<Gallery>,
    state: DockState,
    /// The width of the game's picture, in points.
    width: f32,
    /// How far the window reaches above the game. See [`super::window`].
    lift: f32,
    /// The height of the dock, and where its menu or list is in the window.
    height: f32,
    popover: [f32; 4],
    /// What the gallery was told last about where the dock is.
    outline: Vec<[f32; 4]>,
    hovered: bool,
    open: Option<Open>,
    filter: TextEdit,
    name: TextEdit,
    /// The draft whose name is in the field.
    named: u64,
    seconds: TextEdit,
    /// Whether a text field has the keyboard.
    editing: bool,
    click: Option<Click>,
    /// The change of DNA that the dock lit up for last.
    applied: u64,
    /// Where the round buttons are in the window, and how far their colors have moved on.
    places: [[f32; 4]; 3],
    flows: [Flow; 3],
    /// Whether the window has the right styles.
    settled: bool,
}

fn strip_position(position: DockPosition) -> StripPosition {
    match position {
        DockPosition::Left => StripPosition::Left,
        DockPosition::Center => StripPosition::Center,
        DockPosition::Right => StripPosition::Right,
    }
}

/// Where the dock's window begins in the game, in points.
pub fn window_left(game: f32, window: f32, position: DockPosition) -> f32 {
    match position {
        DockPosition::Left => 0.0,
        DockPosition::Center => (game - window) / 2.0,
        DockPosition::Right => game - window,
    }
}

impl DockView {
    pub fn new(gallery: AppHandle<Gallery>) -> DockView {
        DockView {
            gallery,
            state: DockState::default(),
            width: 1920.0,
            lift: 0.0,
            height: 0.0,
            popover: [0.0; 4],
            outline: Vec::new(),
            hovered: false,
            open: None,
            filter: TextEdit::default(),
            name: TextEdit::default(),
            named: 0,
            seconds: TextEdit::default(),
            editing: false,
            click: None,
            applied: 0,
            places: Default::default(),
            flows: [0.0, 0.0, 5.3].map(|ahead| Flow {
                ahead,
                ..Default::default()
            }),
            settled: false,
        }
    }

    /// Takes over what the gallery decided.
    pub fn receive(&mut self, state: DockState, width: f32, lift: f32, tx: &mut Tx) {
        (self.width, self.lift) = (width, lift);
        let had_fields = matches!(
            self.state.panel,
            Panel::Draft { .. } | Panel::Framing { .. }
        );
        if had_fields && discriminant(&self.state.panel) != discriminant(&state.panel) {
            /* They are gone, and so is the reason to have the keyboard. */
            self.open = None;
            self.stop_editing(tx);
        }
        if let Panel::Draft { id, name, imported } = &state.panel
            && *id != self.named
        {
            self.named = *id;
            self.name.replace_text(name.as_str());
            if !name.is_empty() {
                self.name.set_selection(0, name.len());
            }
            /* An import can take a while. Until then, the keys belong to the game again. */
            if !imported {
                tx.focus("draft-name", false);
            }
        }
        if !self.seconds.focused {
            self.seconds.replace_text(state.loop_seconds.to_string());
        }
        let applied = state.link.as_ref().and_then(|link| link.applied.as_ref());
        let was_applied = applied.is_some_and(|applied| applied.id != self.applied);
        self.applied = applied.map_or(self.applied, |applied| applied.id);
        let is_draft = |panel: &Panel| matches!(panel, Panel::Draft { .. });
        let was_added = is_draft(&state.panel) && !is_draft(&self.state.panel);
        match &mut self.click {
            Some(_) if matches!(state.panel, Panel::Error { .. }) => self.end_click(tx),
            Some(click) if click.button == Round::Apply => click.is_done |= was_applied,
            Some(click) => click.is_done |= was_added,
            /* "Try again" was clicked, not the button itself. */
            None if was_applied => {
                self.click = Some(Click {
                    button: Round::Apply,
                    splash: Splash::default(),
                    is_done: true,
                    light_from: 0.0,
                });
            }
            None => {}
        }
        let was_saved = matches!(self.state.panel, Panel::Success { .. });
        if was_saved && state.panel == Panel::Compact {
            self.tuck_away(tx);
        }
        self.state = state;
        self.follow_click(tx.clock(), tx);
    }

    fn press_round(&mut self, button: Round, tx: &mut Tx) {
        let [_, _, width, height] = self.places[button as usize];
        let point = tx.press_point();
        let command = match button {
            Round::QuickAdd => Command::QuickAdd,
            Round::Import => Command::Import,
            Round::Apply => Command::Apply,
        };
        self.send(command, tx);
        self.click = Some(Click {
            button,
            splash: Splash {
                at: point.map_or([width / 2.0, height / 2.0], |point| [point.x, point.y]),
                drop: Some(Moment::start(splash::DROP_SECONDS, tx)),
                light: None,
                is_blue: button == Round::QuickAdd,
            },
            is_done: false,
            light_from: tx.clock() + DROP_FIRST,
        });
        tx.wake_after(Duration::from_secs_f64(DROP_FIRST));
    }

    /// Lights up the dock once the work for a click is done, and ends the click after that. True
    /// when something on screen changed.
    fn follow_click(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(click) = &mut self.click else {
            return false;
        };
        let is_over = match click.splash.light {
            Some(light) => light.is_over(now),
            None if click.is_done => {
                let starts = now >= click.light_from;
                if starts {
                    click.splash.light = Some(Moment::start(splash::LIGHT_SECONDS, tx));
                }
                return starts;
            }
            /* The gallery may have had a reason to do nothing. */
            None => !self.state.busy && click.splash.drop.is_none_or(|drop| drop.is_over(now)),
        };
        if is_over {
            /* The way is free for the game again, unless the user went on in the dock. */
            let was_applied = click.button == Round::Apply && click.is_done;
            self.end_click(tx);
            if was_applied && self.open.is_none() {
                self.tuck_away(tx);
            }
        }
        is_over
    }

    fn end_click(&mut self, tx: &mut Tx) {
        if let Some(click) = self.click.take() {
            let flow = &mut self.flows[click.button as usize];
            *flow = click.flow(*flow, tx.t()).afterwards();
            tx.animated();
        }
    }

    /// The pointer does not have to leave for this.
    fn tuck_away(&mut self, tx: &mut Tx) {
        self.open = None;
        self.hovered = false;
        self.stop_editing(tx);
    }

    /// The game is no longer in front.
    pub fn leave(&mut self, tx: &mut Tx) {
        self.open = None;
        self.hovered = false;
        self.editing = false;
        self.end_click(tx);
        tx.blur();
    }

    fn revealed(&self) -> bool {
        self.hovered
            || self.open.is_some()
            || self.editing
            || self.state.busy
            || self.click.is_some()
    }

    /// Whether the dock shows more than its bar.
    fn expanded(&self) -> bool {
        match self.state.panel {
            Panel::Compact => false,
            Panel::Framing { .. } => self.revealed(),
            _ => true,
        }
    }

    fn send(&mut self, command: Command, tx: &mut Tx) {
        self.open = None;
        self.end_click(tx);
        self.stop_editing(tx);
        self.gallery
            .update(move |s, tx| s.dock_command(command, tx));
    }

    fn start_editing(&mut self, tx: &mut Tx) {
        if self.editing {
            return;
        }
        /* The gallery has to know first. Otherwise it would take this for leaving the game. */
        self.editing = true;
        self.gallery.update(|s, _| s.dock_editing(true));
        /* Windows refuses if the user went on in the game meanwhile. */
        if !take_keyboard() {
            self.stop_editing(tx);
        }
    }

    /// Gives the keyboard back to the game.
    fn stop_editing(&mut self, tx: &mut Tx) {
        if !self.editing {
            return;
        }
        self.editing = false;
        tx.blur();
        self.gallery.update(|s, _| s.dock_editing(false));
    }

    fn create(&mut self, frame: bool, tx: &mut Tx) {
        let name = self.name.text.to_string();
        self.send(Command::Create { name, frame }, tx);
    }

    /// Takes over the time for finding a smooth loop.
    fn typed_seconds(&mut self) {
        let typed = self.seconds.text.trim().parse::<f64>().unwrap_or(0.0);
        let seconds = capture::settings::loop_search_seconds(typed);
        self.seconds.replace_text(seconds.to_string());
        if seconds != self.state.loop_seconds {
            self.gallery.update(move |s, tx| {
                s.dock_command(Command::SetLoopSeconds(seconds), tx);
            });
        }
    }
}

impl Click {
    /// The colors of the button hurry from the click until its work is done, or until now.
    fn flow(&self, flow: Flow, now: f64) -> Flow {
        let Splash { drop, light, .. } = self.splash;
        let hurry = drop.map(|drop| {
            let ends = light.map_or(now, |light| light.started);
            (drop.started as f32, (ends - drop.started) as f32)
        });
        Flow {
            hurry: hurry.unwrap_or(flow.hurry),
            ..flow
        }
    }
}

/// Only arrives here while a text field of the dock has the keyboard.
fn escape(view: &mut DockView, tx: &mut Tx) {
    view.stop_editing(tx);
    if view.open.take().is_some() {
        return;
    }
    match view.state.panel {
        Panel::Draft { .. } => view.send(Command::Close, tx),
        Panel::Error { live: true, .. } => view.send(Command::CloseLinkError, tx),
        Panel::Capturing { .. } => view.send(Command::CancelCapture, tx),
        _ => {}
    }
}

type Press = fn(&mut DockView, &mut Tx);

fn pressable(
    element: El,
    key: &str,
    label: &str,
    press: impl Fn(&mut DockView, &mut Tx) + 'static,
) -> El {
    element
        .key(key.to_owned())
        .role("button")
        .label(label)
        .focusable(true)
        .hover_group()
        .on_press(press)
}

fn button_text(label: &str, weight: f32, color: Color) -> El {
    text(label)
        .font(font(READING, weight))
        .color(color)
        .a11y_hidden()
}

fn button_icon(shape: Option<&'static Icon>, color: Color) -> Option<El> {
    shape.map(|shape| icon(shape, 16.0, color))
}

fn usable(element: El, on: bool) -> El {
    element.disabled(!on).opacity(if on { 1.0 } else { 0.42 })
}

fn plain_button(key: &str, label: &str, on: bool, press: Press) -> El {
    let button = row().min_h(34.0).px(13.0).gap(7.0).center().radius(11.0);
    usable(pressable(button, key, label, press), on)
        .hover_fill(rgba(0xffffff, 0.6))
        .child(button_text(label, 400.0, rgb(DARK_TEXT)).group_color(ink()))
}

fn light_button(
    key: &str,
    shape: Option<&'static Icon>,
    label: &str,
    on: bool,
    press: Press,
) -> El {
    let button = row().min_h(34.0).px(13.0).gap(7.0).center().radius(11.0);
    usable(pressable(button, key, label, press), on)
        .fill(rgba(0xffffff, 0.52))
        .hover_fill(Color::WHITE)
        .border(1.0, line())
        .children(button_icon(shape, ink()))
        .child(button_text(label, 400.0, ink()))
}

fn dark_button(key: &str, shape: Option<&'static Icon>, label: &str, on: bool, press: Press) -> El {
    let button = row().min_h(34.0).px(13.0).gap(7.0).center().radius(11.0);
    usable(pressable(button, key, label, press), on)
        .fill(rgb(0x24242e))
        .hover_fill(rgb(0x373243))
        .box_shadow(shadow(4.0, 12.0, rgba(0x1d1e26, 0.13)))
        .children(button_icon(shape, Color::WHITE))
        .child(button_text(label, 680.0, Color::WHITE))
}

fn small_button(key: &str, shape: &'static Icon, label: &str, press: Press) -> El {
    let button = row()
        .size(34.0, 34.0)
        .center()
        .radius(10.0)
        .press_scale(0.93);
    pressable(button, key, label, press)
        .help(label)
        .hover_fill(rgba(0xffffff, 0.78))
        .child(icon(shape, 16.0, rgb(DARK_TEXT)).group_color(ink()))
}

/// A text field that borrows the keyboard from the game.
fn field(
    key: &'static str,
    label: &str,
    edit: &TextEdit,
    edited: impl for<'a> Fn(&'a mut DockView) -> &'a mut TextEdit + 'static,
) -> El {
    text_input(edit, font(READING, 400.0))
        .key(key)
        .label(label)
        .single_line()
        .w_full()
        .h(38.0)
        .px(11.0)
        .align_y(Align::Center)
        .radius(10.0)
        .fill(rgba(0xffffff, 0.68))
        .border(1.0, line())
        .focus_within_ring(1.0, 0.0, rgba(0x6c5ce7, 0.45))
        .color(ink())
        .selection_color(selected_text())
        .on_edit(edited)
        .on_input_press(|view: &mut DockView, _, tx| {
            view.start_editing(tx);
            false
        })
        .on_focus_change(|view: &mut DockView, focused, tx| {
            if focused {
                view.start_editing(tx);
            }
        })
}

pub fn dock_view(view: &DockView, cx: &mut Cx<DockView>) -> El {
    let state = &view.state;
    let expanded = view.expanded();
    let resting = view.is_resting();
    let (window, height) = cx.window_size();
    let (left, width) = view.strip();
    let border = match &state.panel {
        _ if resting => rgba(0xffffff, 0.82),
        Panel::Capturing { .. } => rgba(0xb94c41, 0.38),
        Panel::Error { .. } => rgba(0xb94c41, 0.42),
        Panel::Success { .. } => rgba(0x3e7659, 0.32),
        _ => rgba(0xffffff, 0.94),
    };
    let radius = if resting {
        7.0
    } else if expanded {
        20.0
    } else {
        16.0
    };
    let least = if resting { RESTING } else { BAR };
    let shell = col()
        .key("dock")
        .label("Bloodline game dock")
        .absolute(left, 0.0)
        .w(width)
        .min_h(least)
        .corners([0.0, 0.0, radius, radius])
        .fill(rgba(0xf9f9fc, if resting { 0.86 } else { 0.95 }))
        .border(1.0, border)
        .hit()
        .on_background_press(|view: &mut DockView| view.open = None)
        .on_layout_tx(|view: &mut DockView, rect: [f32; 4], _| {
            view.height = rect[3];
            view.report_outline();
        })
        .on_hover_change(|view: &mut DockView, inside, tx| {
            if inside {
                let_go_of_keyboard_unless(view.editing);
            } else if matches!(view.state.panel, Panel::Framing { .. }) {
                /* The seconds must not keep the panel over the portrait. */
                view.stop_editing(tx);
            }
            view.hovered = inside;
        });
    let shell = if resting {
        shell.box_shadow(shadow(2.0, 10.0, rgba(0x1c192d, 0.18)))
    } else {
        shell
            .box_shadow(shadow(14.0, 38.0, rgba(0x25213d, 0.2)))
            .box_shadow(shadow(2.0, 8.0, rgba(0x25213d, 0.07)))
    };
    let handle = resting.then(|| {
        el().absolute(width / 2.0 - 22.0, 1.0)
            .size(44.0, 2.0)
            .radius(1.0)
            .fill(accent().alpha(0.85))
    });
    /* Cuts off what does not fit yet while the dock grows. The shadow stays outside of this. */
    let content = col()
        .key("dock-content")
        .w_full()
        .min_h(least)
        .clip_corners([0.0, 0.0, radius, radius])
        .children(handle)
        .children((!resting).then(|| bar(view, cx)))
        .children(expanded.then(|| {
            let (name, body) = match &state.panel {
                Panel::Compact => return el(),
                Panel::Draft { .. } => ("draft", draft(view)),
                Panel::Framing { name } => ("framing", framing(view, name)),
                Panel::Capturing { phase } => ("capturing", capturing(state, *phase, cx)),
                Panel::Success {
                    message,
                    undo_until,
                } => ("success", success(state, message, *undo_until, cx)),
                Panel::Error {
                    message,
                    live,
                    again,
                } => ("error", error(state, message, *live, *again)),
            };
            col()
                .key("dock-body")
                .w_full()
                .transition(Transition::opacity())
                .child(body.key(name))
        }));
    /* Where a pointer aims that was thrown against the edge of the screen. */
    let above = (view.lift > 0.0).then(|| {
        el().key("dock-above")
            .absolute(0.0, -view.lift)
            .size(width, view.lift)
            .hit()
    });
    let light = view.click.as_ref().filter(|_| !cx.is_reduced_motion());
    let light = light.map(|click| {
        let [x, y, w, h] = view.places[click.button as usize];
        let button = [x - left, y - view.lift, w, h];
        click.splash.around((width, BAR), button).key("light")
    });
    let shell = shell.children(light).child(content).children(above);
    let reach = resting.then(|| {
        el().key("dock-reach")
            .absolute(left, 0.0)
            .size(width, REACH)
            .hit()
            .on_hover_change(|view: &mut DockView, inside, tx| {
                if inside {
                    let_go_of_keyboard_unless(view.editing);
                    view.hovered = true;
                    splash::prepare(tx);
                }
            })
    });
    let popup = view.open.map(|open| match open {
        Open::Collections { from_draft } => collections(view, from_draft, left),
        Open::Menu => menu(state, left + width),
        Open::Help => help(state, left + width),
    });
    let stage = el()
        .key("stage")
        .absolute(0.0, view.lift)
        .size(window, (height - view.lift).max(0.0));
    el().key("page")
        .w_full()
        .h_full()
        .on_escape(escape)
        .on_window_focus(|view: &mut DockView, focused, tx| {
            if !focused && view.editing {
                view.editing = false;
                view.open = None;
                tx.blur();
                let_go_of_keyboard();
                view.gallery.update(|s, tx| s.dock_left(tx));
            }
        })
        .child(stage.child(shell).children(reach).children(popup))
}

fn let_go_of_keyboard_unless(editing: bool) {
    if !editing {
        let_go_of_keyboard();
    }
}

impl DockView {
    fn is_resting(&self) -> bool {
        !self.revealed() && !self.expanded()
    }

    /// Where the dock begins in its window, and how wide it is.
    fn strip(&self) -> (f32, f32) {
        let position = strip_position(self.state.position);
        let strip = DockStrip::new(self.width.into(), self.is_resting(), position);
        let window = self.width.min(super::window::DOCK_SIZE.0);
        let left = strip.x as f32 - window_left(self.width, window, self.state.position);
        (left, strip.width as f32)
    }

    /// Tells the gallery which parts of the screen belong to the dock, for the pointer's sake.
    /// They are a point larger than what is drawn, and never smaller while the dock moves.
    fn report_outline(&mut self) {
        let (left, width) = self.strip();
        let height = match self.state.panel {
            _ if self.is_resting() => REACH,
            Panel::Compact => BAR,
            _ => self.height.max(BAR),
        };
        let dock = [left, 0.0, width, height];
        let [x, y, width, height] = self.popover;
        let popover = self.open.map(|_| [x, y - self.lift, width, height]);
        let around = |[x, y, width, height]: [f32; 4]| {
            let top = (y.floor() - 1.0).max(0.0);
            let bottom = y.floor() + height.ceil() + 1.0;
            [x.floor() - 1.0, top, width.ceil() + 2.0, bottom - top]
        };
        let outline: Vec<_> = [dock].into_iter().chain(popover).map(around).collect();
        if outline != self.outline {
            self.outline = outline.clone();
            self.gallery.update(move |s, _| s.dock_outline(outline));
        }
    }
}

/// Runs before every frame of the dock.
pub fn poll(view: &mut DockView, now: f64, tx: &mut Tx) -> bool {
    view.settled = view.settled || settle_overlay(DOCK_TITLE);
    view.report_outline();
    /* The keyboard is only borrowed while something in the dock uses it. */
    let is_done = view.editing && tx.focused().is_none();
    if is_done {
        view.stop_editing(tx);
    }
    view.follow_click(now, tx) || is_done
}

fn divider() -> El {
    el().size(1.0, 19.0).fill(line())
}

fn bar(view: &DockView, cx: &mut Cx<DockView>) -> El {
    let state = &view.state;
    let compact = state.panel == Panel::Compact;
    let ready = compact && !state.busy;
    let seal = row()
        .size(27.0, 29.0)
        .center()
        .radius(9.0)
        .fill(ink())
        .child(text("B").font(font(READING, 760.0)).color(Color::WHITE))
        .child(
            el().absolute(22.0, -2.0)
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(rgb(0x7c6df0))
                .box_shadow(ring(2.0, rgb(0xf8f8fb))),
        );
    let connected = el()
        .size(5.0, 5.0)
        .radius(2.5)
        .fill(rgb(0x62ae83))
        .box_shadow(ring(3.0, rgba(0x62ae83, 0.12)))
        .role("status")
        .label("CK3 connected");
    let link = state.link.as_ref();
    let applied = link.and_then(|link| link.applied.as_ref());
    let time = cx.unix_ms();
    /* It would push Apply aside while the dock lights up around it. */
    let applies = view.click.as_ref().map(|click| click.button) == Some(Round::Apply);
    let undo = applied.filter(|applied| applied.undo_until > time && !applies);
    if undo.is_some() {
        cx.wake_at_unix(time - time.rem_euclid(500) + 500);
    }
    let can_choose = !state.busy && matches!(state.panel, Panel::Compact | Panel::Draft { .. });
    let label = format!("Destination: {}", state.collection);
    let chosen = if state.collection.is_empty() {
        "Choose collection"
    } else {
        state.collection.as_str()
    };
    /* With Undo, there is only as much room for the name as the buttons leave. */
    let destination = row()
        .max_w(if undo.is_some() { 96.0 } else { 180.0 })
        .min_w(0.0)
        .shrink()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .radius(10.0);
    let destination = usable(
        pressable(destination, "destination", &label, |view, tx| {
            view.toggle_collections(false, tx)
        }),
        can_choose,
    )
    .hover_fill(rgba(0xffffff, 0.72))
    .child(
        text(chosen)
            .font(font(READING, 400.0))
            .color(rgb(DARK_TEXT))
            .group_color(ink())
            .truncate()
            .a11y_hidden(),
    )
    .child(icon(&CHEVRON, 16.0, rgb(DARK_TEXT)).group_color(ink()));
    let add_help = if state.can_add {
        "Create a character from the DNA in your clipboard"
    } else {
        "Copy persistent or Base64 DNA in CK3 to use Quick add"
    };
    let moves = !cx.is_reduced_motion();
    let add = round_button(view, Round::QuickAdd, ready && state.can_add, moves).help(add_help);
    let note = match &state.panel {
        Panel::Draft { imported: true, .. } => "Persistent DNA",
        Panel::Draft { .. } => "DNA copied",
        _ if state.can_add => "DNA copied",
        _ => "",
    };
    row()
        .key("dock-bar")
        .w_full()
        .h(BAR - 2.0)
        .px(7.0)
        .gap(6.0)
        .items_center()
        .transition(Transition::opacity())
        .child(
            row()
                .pl(5.0)
                .pr(if undo.is_some() { 2.0 } else { 8.0 })
                .gap(8.0)
                .items_center()
                .child(seal)
                .child(connected),
        )
        .child(destination)
        .child(divider())
        .child(add)
        .children(
            link.map(|link| link_buttons(view, link, ready, moves))
                .into_iter()
                .flatten(),
        )
        .children(undo.map(|applied| undo_button(applied, time, ready)))
        .child(el().grow(1.0))
        .child(text(note).font(font(BODY, 400.0)).color(sage()).px(7.0))
        .child(small_button(
            "dock-menu",
            &MORE,
            "More dock options",
            |view, tx| {
                let closed = view.open == Some(Open::Menu);
                view.open = (!closed).then_some(Open::Menu);
                view.stop_editing(tx);
            },
        ))
}

fn link_buttons(view: &DockView, link: &LinkState, ready: bool, moves: bool) -> Vec<El> {
    let target = link.target.as_deref();
    let import_help = match target {
        Some(name) => format!("Import persistent DNA from {name}"),
        None => "Open a character window in CK3 to import DNA".into(),
    };
    let apply_help = match (target, &link.source) {
        (None, _) => "Open a character window in CK3 to apply DNA".into(),
        (_, None) => {
            "Copy persistent or Base64 DNA, or select a gallery character with persistent DNA"
                .into()
        }
        (Some(name), Some(source)) => format!("Apply {source} to {name} in CK3"),
    };
    let can_import = ready && target.is_some();
    let can_apply = can_import && link.source.is_some();
    let import = round_button(view, Round::Import, can_import, moves);
    let apply = round_button(view, Round::Apply, can_apply, moves);
    vec![divider(), import.help(import_help), apply.help(apply_help)]
}

fn undo_button(applied: &Applied, time: i64, ready: bool) -> El {
    let seconds = (applied.undo_until - time + 999) / 1000;
    light_button(
        "undo-apply",
        None,
        &format!("Undo {seconds}s"),
        ready,
        |view, tx| {
            view.send(Command::UndoApply, tx);
        },
    )
    .min_w(86.0)
    .px(10.0)
    .help(format!(
        "Undo the latest DNA application to {}",
        applied.name
    ))
}

/// A round button. It is full of light while it can be used, and also while it works.
fn round_button(view: &DockView, button: Round, on: bool, moves: bool) -> El {
    let (key, shape, label) = match button {
        Round::QuickAdd => ("quick-add", &PLUS, "Quick add"),
        Round::Import => ("import", &DOWNLOAD, "Import"),
        Round::Apply => ("apply", &APPLY, "Apply"),
    };
    let click = view.click.as_ref().filter(|click| click.button == button);
    let lit = on || click.is_some();
    let is_halo = button == Round::QuickAdd;
    /* The ring around the halo needs room as well. */
    let (padding, words) = if is_halo {
        (14.0, Color::WHITE)
    } else {
        (11.0, rgb(0x10131a))
    };
    let color = if lit { words } else { rgb(DARK_TEXT) };
    let element = row()
        .h(PILL)
        .px(padding)
        .gap(6.0)
        .center()
        .radius(PILL / 2.0)
        .press_scale(0.95)
        .press_group();
    /* While it works, it only looks as if it could be used. */
    let press = move |view: &mut DockView, tx: &mut Tx| {
        if on {
            view.press_round(button, tx);
        }
    };
    let element = usable(pressable(element, key, label, press), lit)
        .on_layout(move |view: &mut DockView, place| view.places[button as usize] = place);
    let flow = view.flows[button as usize];
    let flow = click.map_or(flow, |click| click.flow(flow, STILL_WORKING));
    /* After a click, the light fades out if the button cannot be used then. */
    let fading = |light: El| match click {
        Some(_) => light.transition(Transition::opacity()),
        None => light,
    };
    let element = if !lit {
        element.fill(rgb(0xf2f1f6)).border(1.0, line())
    } else if is_halo {
        element
            .child(halo::more_light(PILL).key("more-light"))
            .child(fading(halo::light(PILL, flow, moves).key("light")))
    } else {
        element
            .box_shadow(shadow(3.0, 10.0, rgba(0x0a73fd, 0.16)))
            .child(fading(aurora::light(PILL, flow, moves).key("light")))
            .child(aurora::more_light(PILL).key("more-light"))
    };
    /* The keys keep Rune from taking one part for another when the light goes on or off. */
    let pressed = lit.then(|| splash::pressed(PILL).key("pressed"));
    let ink = click.filter(|_| moves);
    let ink = ink.and_then(|click| click.splash.ink(PILL).map(|ink| ink.key("ink")));
    let mark = match click {
        Some(click) if click.splash.light.is_some() => icon(&DONE, 16.0, color).key("done"),
        Some(_) if moves => splash::spinner(16.0, color).key("spinner"),
        _ => icon(shape, 16.0, color).key("icon"),
    };
    let words = text(label)
        .key("label")
        .font(font(CONTROL, 680.0))
        .color(color)
        .a11y_hidden();
    let element = element.children(pressed).children(ink);
    if lit && is_halo {
        /* White is hard to read on this light blue without something darker around it. */
        let shade = rgb(0x07306e);
        return element
            .child(mark.drop_shadow(0.0, 0.5, 2.0, shade))
            .child(words.text_shadow(0.0, 0.5, 2.0, shade));
    }
    element.child(mark).child(words)
}

fn body() -> El {
    col().w_full().pt(6.0).px(18.0).pb(18.0)
}

fn heading(kind: Option<&str>, title: &str, close: Option<(&str, Press)>) -> El {
    row()
        .w_full()
        .mt(2.0)
        .mb(12.0)
        .gap(12.0)
        .items_start()
        .justify_between()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .children(kind.map(|kind| {
                    text(kind)
                        .font(spaced(MICRO, 750.0, 0.14))
                        .color(accent())
                        .mb(5.0)
                }))
                .child(
                    text(title)
                        .font(spaced(18.0, 700.0, -0.025).lh(23.4))
                        .color(ink())
                        .wrap_anywhere(),
                ),
        )
        .children(close.map(|(label, press)| small_button("close-panel", &CLOSE, label, press)))
}

fn field_label(label: &str) -> El {
    text(label).font(font(BODY, 400.0)).color(rgb(DARK_TEXT))
}

fn draft(view: &DockView) -> El {
    let state = &view.state;
    let on = !state.busy;
    let name = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .child(field_label("Name (optional)"))
        .child(
            field("draft-name", "Name (optional)", &view.name, |view| {
                &mut view.name
            })
            .placeholder("Unnamed character", rgb(0x727380))
            .max_len(120)
            .select_all_on_focus(true)
            .on_submit(|view: &mut DockView, tx| view.create(true, tx)),
        );
    let open = view.open == Some(Open::Collections { from_draft: true });
    let chosen = if state.collection.is_empty() {
        "Choose collection"
    } else {
        state.collection.as_str()
    };
    let button = row()
        .w_full()
        .h(38.0)
        .px(11.0)
        .gap(8.0)
        .items_center()
        .radius(10.0);
    let destination = usable(
        pressable(
            button,
            "draft-destination",
            &format!("Destination: {chosen}"),
            |view, tx| {
                view.toggle_collections(true, tx);
            },
        ),
        on && !state.collections.is_empty(),
    )
    .expanded(open)
    .fill(rgba(0xffffff, 0.68))
    .border(1.0, line())
    .hover_border(rgba(0x6c5ce7, 0.45))
    .hover_fill(Color::WHITE)
    .child(
        text(chosen)
            .font(font(READING, 400.0))
            .color(ink())
            .truncate()
            .grow(1.0)
            .a11y_hidden(),
    )
    .child(icon(&CHEVRON, 16.0, rgb(DARK_TEXT)));
    let destination = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .child(field_label("Destination"))
        .child(destination);
    let create = if state.busy {
        "Creating…"
    } else {
        "Create & frame"
    };
    body()
        .child(heading(
            None,
            "New character",
            Some(("Cancel new character", |view, tx| {
                view.send(Command::Discard, tx);
            })),
        ))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .mb(14.0)
                .child(name)
                .child(destination),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_end()
                .child(plain_button("draft-cancel", "Cancel", true, |view, tx| {
                    view.send(Command::Close, tx);
                }))
                .child(light_button(
                    "save-dna",
                    None,
                    "Save DNA only",
                    on,
                    |view, tx| {
                        view.create(false, tx);
                    },
                ))
                .child(dark_button("create", None, create, on, |view, tx| {
                    view.create(true, tx)
                })),
        )
}

fn framing(view: &DockView, name: &str) -> El {
    let on = !view.state.busy;
    let seconds = row()
        .gap(5.0)
        .items_center()
        .child(
            field(
                "loop-seconds",
                "Smooth loop search in seconds",
                &view.seconds,
                |view| &mut view.seconds,
            )
            .w(52.0)
            .h(29.0)
            .px(5.0)
            .radius(8.0)
            .align(Align::Center)
            .max_len(2)
            .on_submit(|view: &mut DockView, tx| view.stop_editing(tx))
            .chain_on_focus_change(|view: &mut DockView, focused, _| {
                if !focused {
                    view.typed_seconds();
                }
            }),
        )
        .child(text("sec").font(font(CAPTION, 400.0)).color(rgb(0x727380)));
    let live = light_button(
        "live-portrait",
        Some(&RECORD),
        "Live portrait",
        on,
        |view, tx| {
            view.typed_seconds();
            view.send(Command::Record, tx);
        },
    );
    body()
        .child(heading(
            Some("PORTRAIT FRAMING"),
            if name.is_empty() {
                "New character"
            } else {
                name
            },
            Some(("Cancel and remove new character", |view, tx| {
                view.send(Command::Discard, tx)
            })),
        ))
        .child(
            text("Drag the square to move it. Use its corners to resize.")
                .font(font(CONTROL, 400.0))
                .color(rgb(DARK_TEXT)),
        )
        .child(
            row()
                .w_full()
                .mt(14.0)
                .gap(8.0)
                .items_center()
                .child(plain_button(
                    "reset-frame",
                    "Reset frame",
                    on,
                    |view, tx| {
                        view.send(Command::ResetFrame, tx);
                    },
                ))
                .child(el().grow(1.0))
                .child(plain_button(
                    "skip-portrait",
                    "Skip portrait",
                    on,
                    |view, tx| {
                        view.send(Command::SkipPortrait, tx);
                    },
                ))
                .child(live)
                .child(dark_button(
                    "snapshot",
                    Some(&CAMERA),
                    "Snapshot",
                    on,
                    |view, tx| {
                        view.send(Command::Snapshot, tx);
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .mt(7.0)
                .gap(8.0)
                .items_center()
                .child(plain_button(
                    "keep-close",
                    "Keep & close",
                    true,
                    |view, tx| {
                        view.send(Command::Close, tx);
                    },
                ))
                .child(el().grow(1.0))
                .child(
                    text("Smooth loop search")
                        .font(font(CAPTION, 400.0))
                        .color(rgb(DARK_TEXT)),
                )
                .child(seconds)
                .child(el().w(112.0)),
        )
}

fn capturing(state: &DockState, phase: Phase, cx: &mut Cx<DockView>) -> El {
    let now = cx.unix_ms();
    let hotkey = state.hotkey;
    let press = |to: &str| format!("Press {hotkey} to {to}");
    let (label, detail, time, action) = match phase {
        Phase::Recording { since } => (
            "Recording live portrait",
            press("stop"),
            Some(now - since as i64),
            Some("Stop"),
        ),
        Phase::Searching { until, finishing } => (
            "Finding a smooth loop",
            "Press again to finish now".into(),
            Some(until as i64 - now + 999),
            (!finishing).then_some("Finish now"),
        ),
        Phase::Saving => (
            "Saving portrait",
            "Keep CK3 visible for a moment".into(),
            None,
            None,
        ),
        _ => (
            "Preparing capture",
            "Keep CK3 visible for a moment".into(),
            None,
            None,
        ),
    };
    if time.is_some() {
        cx.wake_at_unix(now - now.rem_euclid(250) + 250);
    }
    let stop = action.map(|label| {
        dark_button("stop-recording", None, label, true, |view, tx| {
            view.send(Command::Record, tx)
        })
        .fill(rgb(0xa94d42))
        .hover_fill(rgb(0xbd574a))
    });
    let dot = el().size(8.0, 8.0).radius(4.0).fill(rgb(0xc85e50));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(label)
                .font(font(CONTROL, 650.0))
                .color(ink())
                .truncate(),
        )
        .child(
            text(detail)
                .font(font(BODY, 400.0))
                .color(rgb(DARK_TEXT))
                .truncate(),
        );
    body().child(
        row()
            .w_full()
            .px(7.0)
            .gap(10.0)
            .items_center()
            .child(pulsing(dot))
            .child(words)
            .children(time.map(|time| text(clock(time)).font(font(CONTROL, 400.0)).color(accent())))
            .children(stop)
            .child(small_button(
                "cancel-capture",
                &CLOSE,
                "Cancel capture",
                |view, tx| {
                    view.send(Command::CancelCapture, tx);
                },
            )),
    )
}

fn success(state: &DockState, message: &str, undo_until: i64, cx: &mut Cx<DockView>) -> El {
    let can_undo = undo_until > cx.unix_ms();
    if can_undo {
        cx.wake_at_unix(undo_until);
    }
    let mark = row()
        .size(30.0, 30.0)
        .center()
        .radius(15.0)
        .fill(rgb(0xe2f0e7))
        .child(icon(&CHECK, 16.0, sage()));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(format!("Saved to {}", state.collection))
                .font(font(CONTROL, 650.0))
                .color(ink())
                .truncate(),
        )
        .child(
            text(message)
                .font(font(BODY, 400.0))
                .color(rgb(DARK_TEXT))
                .truncate(),
        );
    body()
        .child(
            row()
                .w_full()
                .px(7.0)
                .gap(10.0)
                .items_center()
                .child(mark)
                .child(words),
        )
        .child(
            row()
                .w_full()
                .mt(14.0)
                .gap(8.0)
                .items_center()
                .child(plain_button(
                    "undo",
                    "Undo",
                    can_undo && !state.busy,
                    |view, tx| {
                        view.send(Command::Undo, tx);
                    },
                ))
                .child(el().grow(1.0))
                .child(light_button(
                    "view-in-gallery",
                    None,
                    "View in gallery",
                    true,
                    |view, tx| {
                        view.send(Command::ViewInGallery, tx);
                    },
                ))
                .child(dark_button("done", None, "Done", true, |view, tx| {
                    view.send(Command::Close, tx)
                })),
        )
}

fn error(state: &DockState, message: &str, live: bool, again: bool) -> El {
    let close: Press = if live {
        |view, tx| view.send(Command::CloseLinkError, tx)
    } else {
        |view, tx| view.send(Command::Close, tx)
    };
    let repeat: Press = if live {
        |view, tx| view.send(Command::RetryLink, tx)
    } else {
        |view, tx| view.send(Command::Retry, tx)
    };
    let repeat = again.then(|| dark_button("try-again", None, "Try again", !state.busy, repeat));
    body()
        .child(heading(
            Some("COULDN’T COMPLETE THAT"),
            message,
            Some(("Dismiss error", close)),
        ))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(light_button("dismiss", None, "Dismiss", true, close))
                .children(repeat),
        )
}

impl DockView {
    fn toggle_collections(&mut self, from_draft: bool, tx: &mut Tx) {
        let from_draft = from_draft || matches!(self.state.panel, Panel::Draft { .. });
        if matches!(self.open, Some(Open::Collections { .. })) {
            self.open = None;
            return self.stop_editing(tx);
        }
        self.filter.replace_text("");
        self.open = Some(Open::Collections { from_draft });
        tx.focus("collection-filter", false);
    }
}

fn popover(width: f32) -> El {
    col()
        .key("popover")
        .w(width)
        .padding(8.0)
        .radius(15.0)
        .fill(rgba(0xf9f9fc, 0.98))
        .border(1.0, rgba(0xffffff, 0.92))
        .box_shadow(shadow(18.0, 60.0, rgba(0x25213d, 0.2)))
        .box_shadow(shadow(2.0, 8.0, rgba(0x25213d, 0.06)))
        .hit()
        .on_background_press(|_: &mut DockView| {})
        .on_layout_tx(|view: &mut DockView, rect: [f32; 4], _| {
            view.popover = rect;
            view.report_outline();
        })
}

fn scrolled(content: El) -> El {
    /* Dragging the scroll bar must not end the search in the list. */
    content
        .scroll_bar_styled(
            ScrollBarStyle::native(rgb(0xcfced8), rgb(0xaaa8b8))
                .inside()
                .width(4.0)
                .hover_width(6.0),
        )
        .preserve_focus_on_press(true)
}

fn label(words: &str) -> El {
    text(words)
        .font(spaced(MICRO, 700.0, 0.12))
        .color(rgb(0x727380))
        .pt(8.0)
        .px(10.0)
        .pb(5.0)
}

/// An entry of a list or menu, with room for more icons in front.
fn option_with(
    key: &str,
    words: &str,
    colors: [Color; 2],
    front: Option<El>,
    press: impl Fn(&mut DockView, &mut Tx) + 'static,
) -> El {
    let option = row()
        .w_full()
        .min_h(38.0)
        .px(10.0)
        .gap(9.0)
        .items_center()
        .radius(9.0);
    let words_shown = text(words)
        .font(font(READING, 400.0))
        .color(colors[0])
        .group_color(colors[1])
        .truncate()
        .grow(1.0)
        .a11y_hidden();
    pressable(option, key, words, press)
        .hover_fill(accent_soft())
        .children(front)
        .child(words_shown)
}

fn option(
    key: String,
    words: &str,
    chosen: bool,
    press: impl Fn(&mut DockView, &mut Tx) + 'static,
) -> El {
    let colors = if chosen {
        [accent(); 2]
    } else {
        [rgb(DARK_TEXT), ink()]
    };
    let option = option_with(&key, words, colors, None, press)
        .checked(chosen)
        .children(chosen.then(|| icon(&CHECK, 16.0, accent())));
    if chosen {
        option.fill(accent_soft())
    } else {
        option
    }
}

fn collections(view: &DockView, from_draft: bool, left: f32) -> El {
    let query = view.filter.text.trim().to_lowercase();
    let names = view.state.collections.iter();
    let names: Vec<&String> = names
        .filter(|name| name.to_lowercase().contains(&query))
        .collect();
    let empty = names.is_empty().then(|| {
        text("No matching collections.")
            .font(font(READING, 400.0))
            .color(rgb(DARK_TEXT))
            .px(10.0)
            .py(14.0)
    });
    let options = names.into_iter().map(|name| {
        let chosen = *name == view.state.collection;
        let choice = name.clone();
        option(format!("choose-{name}"), name, chosen, move |view, tx| {
            view.send(Command::ChooseCollection(choice.clone()), tx);
        })
    });
    let list = popover(if from_draft { 317.0 } else { 320.0 })
        .max_h(if from_draft { 240.0 } else { 310.0 })
        .label("Choose destination collection")
        .child(
            col().w_full().padding(4.0).child(
                field(
                    "collection-filter",
                    "Find a collection",
                    &view.filter,
                    |view| &mut view.filter,
                )
                .placeholder("Find a collection…", rgb(0x727380)),
            ),
        )
        .child(label("DESTINATION"))
        .child(scrolled(
            col()
                .key("dock-collections")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .children(options)
                .children(empty),
        ));
    if from_draft {
        list.absolute(left + 345.0, 158.0)
    } else {
        list.absolute(left + 52.0, 53.0)
    }
}

fn menu(state: &DockState, right: f32) -> El {
    let positions = [
        (DockPosition::Left, "Left"),
        (DockPosition::Center, "Center"),
        (DockPosition::Right, "Right"),
    ];
    let positions = positions.map(|(position, name)| {
        option(
            format!("position-{name}"),
            name,
            state.position == position,
            move |view, tx| {
                view.send(Command::SetPosition(position), tx);
            },
        )
    });
    popover(250.0)
        .role("menu")
        .label("Game dock options")
        .absolute(right - 257.0, 53.0)
        .child(label("DOCK POSITION"))
        .children(positions)
        .child(el().w_full().h(1.0).my(5.0).fill(line()))
        .child(option_with(
            "dock-help",
            "How to use the dock",
            [rgb(DARK_TEXT), ink()],
            Some(icon(&HELP, 16.0, rgb(DARK_TEXT)).group_color(ink())),
            |view, _| view.open = Some(Open::Help),
        ))
        .child(option_with(
            "disable-dock",
            "Disable CK3 dock",
            [rgb(0xa4453b); 2],
            None,
            |view, tx| view.send(Command::Disable, tx),
        ))
}

/// A paragraph with its important words in bold, marked with asterisks.
fn paragraph(words: &str) -> El {
    let mut plain = String::new();
    let mut spans = Vec::new();
    for (index, part) in words.split('*').enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if index % 2 == 1 {
            spans.push(
                rune::Span::new(start, plain.len())
                    .weight(650.0)
                    .color(ink()),
            );
        }
    }
    rune::rich(plain, spans)
        .font(font(CONTROL, 400.0).lh(CONTROL * 1.55))
        .color(rgb(DARK_TEXT))
        .w_full()
}

fn help(state: &DockState, right: f32) -> El {
    let hotkey = state.hotkey;
    let words = [
        "Rest your pointer on the thin top strip to unfold the controls. Move away to tuck them back.".to_owned(),
        "*1.* Use CK3’s Copy DNA option, then choose *Quick add*.".into(),
        "*2.* Name the character inline, then choose *Create & frame* or *Save DNA only*. Cancel before saving adds nothing.".into(),
        "*3.* Move the square over the character. Drag corners to resize.".into(),
        format!("*Snapshot* saves a PNG. *Live portrait* records a video; press *{hotkey}* to stop and find a smooth loop."),
        "*Live Game Link:* open a CK3 character window, then *Import* creates a draft with persistent DNA. Copy persistent or Base64 DNA, or select a gallery character with persistent DNA, then *Apply* writes it immediately. Clipboard DNA takes priority. Persistent DNA applies recognized genes by name, unknown genes are ignored and missing genes retain the character’s current values. Base64 stays positional and should match your game version and mods. After Apply, the dock immediately tucks away without a completion panel. Hover to use Undo within 18 seconds; each new Apply replaces the previous Undo and restarts its countdown. Import and Apply remain available during that countdown.".into(),
        "Keep app running. Clipboard text is checked only while the compact dock is visible.".into(),
    ];
    popover(250.0)
        .label("Game dock help")
        .absolute(right - 257.0, 53.0)
        .max_h(400.0)
        .child(label("HOW IT WORKS"))
        .child(scrolled(
            col()
                .key("dock-help-text")
                .w_full()
                .shrink()
                .min_h(0.0)
                .px(10.0)
                .py(8.0)
                .gap(10.0)
                .scroll(ScrollSpec::default())
                .children(words.iter().map(|words| paragraph(words))),
        ))
        .child(option(
            "close-help".into(),
            "Close help",
            false,
            |view, _| view.open = None,
        ))
}

/// The guide in the gallery's own window.
pub fn guide() -> Vec<El> {
    let words = [
        "Keep Bloodline running, then focus CK3. The dock appears as a thin strip at the top of windowed or borderless games. Hover over it to unfold the controls; move away to tuck them back.",
        "*1.* Choose a destination collection in the dock.",
        "*2.* Copy persistent or Base64 DNA in CK3. *Quick add* becomes available when supported clipboard DNA is detected and opens an editable draft.",
        "*3.* Enter the character name inline, then choose *Create & frame* or *Save DNA only*. Cancel before either action leaves the archive unchanged.",
        "*4.* Move or resize the square over the character. *Snapshot* saves a 450 × 450 PNG.",
        "*5.* *Live portrait* records a 450 × 450 video. Press Ctrl + Alt + G in CK3 to start or stop; Smart Loop then finds a smooth loop.",
        "For Quick add, the dock checks clipboard text only while its compact dock is visible and validates it again on click. Hidden docks do not read the clipboard, and no clipboard history is retained. Exclusive fullscreen may hide external overlays; use borderless mode if that happens. Closing Bloodline closes the dock.",
    ];
    words.iter().map(|words| paragraph(words)).collect()
}

#[cfg(test)]
mod tests;
