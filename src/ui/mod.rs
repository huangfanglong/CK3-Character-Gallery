//! What the gallery looks like. The view only reads the state; every action is one of its methods.

mod appearance;
pub mod aurora;
mod capture;
mod card;
mod chrome;
mod command_dock;
mod comparison;
mod crop;
mod dialogs;
mod editors;
pub mod halo;
pub mod icons;
pub mod ink;
mod library;
pub mod moment;
mod portrait;
mod quick_look;
mod sidebar;
pub mod splash;
mod table;
pub mod theme;
pub mod wave;
pub mod widgets;

use rune::{Color, Cx, El, ScrollSpec, Transition, col, el, row, text};

use crate::gallery::{Dialog, Gallery, Popup, ToastKind};
use icons::{CHECK, icon};
use theme::*;

pub const TITLE_BAR: f32 = 36.0;

/// The sizes that depend on how large the window is.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub sidebar: f32,
    /// Space left and right of the main column's content.
    pub margin: f32,
    pub small: bool,
    pub large: bool,
}

impl Metrics {
    fn new(cx: &Cx<Gallery>) -> Metrics {
        let (width, height) = cx.window_size();
        let (small, large) = (width <= 1350.0, width >= 1700.0);
        Metrics {
            width,
            height,
            scale: cx.env().scale,
            sidebar: if large {
                258.0
            } else if width <= 1100.0 {
                205.0
            } else if small {
                218.0
            } else {
                244.0
            },
            margin: if large {
                38.0
            } else if small {
                23.0
            } else {
                30.0
            },
            small,
            large,
        }
    }

    pub fn main_width(&self) -> f32 {
        self.width - self.sidebar
    }
}

pub fn view(s: &Gallery, cx: &mut Cx<Gallery>) -> El {
    cx.focus_ring(3.0, 3.0, rgba(0x6c5ce7, 0.32));
    s.portraits.next_round();
    let metrics = Metrics::new(cx);
    let is_still = cx.is_reduced_motion();
    let shell = row()
        .key("shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(sidebar::view(s, &metrics))
        .child(library::view(s, &metrics));
    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(canvas())
        .on_any_press(press_outside(cx))
        .child(chrome::bar(s))
        .child(shell)
        .children(
            s.selected_character().map(|character| {
                quick_look::view(s, character, &metrics, is_still, press_outside(cx))
            }),
        )
        .children(s.popup.as_ref().map(|popup| match popup {
            Popup::Menu(menu) => chrome::menu(s, *menu),
            Popup::Filters => command_dock::filters(s),
            Popup::Sort => command_dock::sort_menu(s),
            Popup::Context { x, y, on, from } => {
                chrome::context_menu(s, *x, *y, on, &metrics).focus_return(from.as_str())
            }
        }))
        .children(s.dialog.as_ref().map(|dialog| {
            let sheet = match dialog {
                Dialog::Appearance(edited) => appearance::view(s, edited, &metrics),
                Dialog::Capture(window) => capture::view(s, window, &metrics, cx),
                Dialog::Crop(session) => crop::view(session, &metrics),
                Dialog::Dna {
                    character,
                    text,
                    pasted,
                } => editors::dna(s, character, text, *pasted, &metrics),
                Dialog::Notes { character, text } => editors::notes(s, character, text),
                dialog => dialogs::view(s, dialog),
            };
            /* A dialog that takes the place of another one is a new one, and gets the focus. */
            backdrop(sheet.key(format!("{:?}", std::mem::discriminant(dialog))))
        }))
        .children(toast(s))
}

/// A press anywhere else closes an open menu and ends the choice of collections.
fn press_outside(
    cx: &Cx<Gallery>,
) -> impl Fn(&mut Gallery, rune::PointerButton, rune::PointerEvent, &mut rune::Tx) + 'static {
    let rect = |key: &str| cx.window_layout(key);
    let popup = [
        rect("popup"),
        rect("menus"),
        rect("filter-button"),
        rect("sort-button"),
    ];
    let collections = [
        rect("collection-list"),
        rect("popup"),
        rect("backdrop"),
        rect("compare"),
    ];
    move |s, _, at, _| {
        let inside = |rects: &[Option<[f32; 4]>]| {
            rects.iter().flatten().any(|[x, y, w, h]| {
                (*x..=x + w).contains(&at.window_x) && (*y..=y + h).contains(&at.window_y)
            })
        };
        if s.picked_collections.is_some() && !inside(&collections) {
            s.picked_collections = None;
        }
        if s.popup.is_some() && !inside(&popup) {
            s.popup = None;
        }
    }
}

/// The dimmed page behind a dialog, with the dialog in its middle.
fn backdrop(sheet: El) -> El {
    row()
        .key("backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(rgba(0x221f2d, 0.28))
        .backdrop_blur(frost(16.0, 0.85))
        .transition(Transition::opacity())
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(TITLE_BAR)
                .window_drag()
                .modal_exempt(true),
        )
        .child(sheet)
}

/// The light surface of a dialog. A press beside it changes nothing, as text could be lost.
pub fn sheet(width: f32, padding: f32) -> El {
    col()
        .w(width)
        .padding(padding)
        .radius(22.0)
        .fill(rgba(0xf9f9fc, 0.98))
        .border(1.0, rgba(0xffffff, 0.88))
        .box_shadow(shadow(28.0, 90.0, rgba(0x221d34, 0.24)))
        .box_shadow(inner_ring(1.0, rgba(0x1c1d24, 0.025)))
        .modal_tx(false, |s: &mut Gallery, tx| s.close_dialog(tx))
}

/// A dialog that can need more room than a small window has. It stays below the title bar. The
/// heading and the buttons at its foot are always there, and what is between them scrolls.
pub fn tall_sheet(
    width: f32,
    padding: f32,
    metrics: &Metrics,
    head: [El; 2],
    body: impl IntoIterator<Item = El>,
    foot: El,
) -> El {
    let page = col()
        .key("sheet")
        .w_full()
        .shrink()
        .min_h(0.0)
        .px(padding)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(16.0)
        .children(body);
    let head = col().w_full().px(padding).pt(padding).children(head);
    let foot = col().w_full().px(padding).pb(padding).child(foot);
    sheet(width, 0.0)
        .max_h(tallest_sheet(metrics))
        .child(head)
        .child(widgets::slim_scroll_bar(page))
        .child(foot)
}

pub fn tallest_sheet(metrics: &Metrics) -> f32 {
    metrics.height - 2.0 * (TITLE_BAR + 8.0)
}

/// The surface of menus and panels.
pub fn popover(width: f32, radius: f32) -> El {
    col()
        .key("popup")
        .w(width)
        .radius(radius)
        .fill(rgba(0xf9f9fc, 0.94))
        .backdrop_blur(frost(28.0, 1.2))
        .border(1.0, rgba(0xffffff, 0.9))
        .box_shadow(shadow(18.0, 60.0, rgba(0x25213d, 0.14)))
        .box_shadow(shadow(2.0, 8.0, rgba(0x25213d, 0.06)))
        .raise()
}

fn toast(s: &Gallery) -> Option<El> {
    let toast = s.toast.as_ref()?;
    let (fill, color) = match toast.kind {
        ToastKind::Success => (rgba(0x201f2a, 0.94), Color::WHITE),
        ToastKind::Info => (rgba(0x322d3f, 0.96), rgb(0xf1e7c8)),
    };
    let mark = match toast.kind {
        ToastKind::Success => icon(&CHECK, 15.0, rgb(0x8fd0ab)),
        ToastKind::Info => text("◌").font(font(CONTROL, 400.0)).color(color),
    };
    let message = text(toast.message.as_str())
        .font(font(CONTROL, 400.0))
        .color(color)
        .wrap();
    Some(
        row()
            .key(format!("toast-{}", toast.id))
            .pin(None, None, Some(24.0), Some(22.0))
            .max_w(560.0)
            .px(14.0)
            .py(11.0)
            .gap(9.0)
            .items_center()
            .radius(13.0)
            .fill(fill)
            .border(1.0, rgba(0xffffff, 0.15))
            .box_shadow(shadow(18.0, 60.0, rgba(0x25213d, 0.2)))
            .inert()
            .raise()
            .child(mark)
            .child(message.shrink()),
    )
}
