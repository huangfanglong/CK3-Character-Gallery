//! A character as a card in the grid.

use rune::{Align, Color, DragPayload, El, PayloadHoverPhase, PointerPress, col, el, row, text};

use super::icons::*;
use super::portrait::portrait;
use super::sidebar::insertion_mark;
use super::theme::*;
use super::widgets::pressable;
use crate::gallery::{ContextTarget, Gallery, PictureSize, Place, Reorder};
use archive::Character;

/// Width by height of a portrait on a card.
pub const PORTRAIT_RATIO: f32 = 0.79;

#[derive(Clone, Copy)]
pub struct CardLook {
    pub width: f32,
    pub compact: bool,
    pub scale: f32,
    pub reorderable: bool,
}

impl CardLook {
    /// How high a card with a title of one line is. Rows grow with their longest title.
    pub fn height(&self) -> f32 {
        self.width / PORTRAIT_RATIO + if self.compact { 47.0 } else { 53.0 }
    }
}

/// What a dragged card carries. Its ID is in the state.
#[derive(Clone, Debug)]
pub struct CardDrag;

pub fn color(color: Option<[u8; 3]>, default: Color) -> Color {
    color.map_or(default, |[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])))
}

/// The title's own color and glow.
pub fn title_look(title: El, character: &Character, default: Color) -> El {
    let title = title.color(color(character.title_color, default));
    match character.title_glow_color {
        Some(glow) => {
            let glow = color(Some(glow), default);
            title
                .text_shadow(0.0, 0.0, 4.0, glow)
                .text_shadow(0.0, 0.0, 11.0, glow)
        }
        None => title,
    }
}

pub fn status_dot(ready: bool) -> El {
    let color = if ready { rgb(0x9be2b7) } else { rgb(0xffc393) };
    el().size(6.0, 6.0)
        .radius(3.0)
        .fill(color)
        .box_shadow(shadow(0.0, 6.0, color.alpha(0.4)))
}

/// Opens Quick Look, or chooses the character while several are being chosen.
pub fn press(s: &mut Gallery, id: &str, tx: &mut rune::Tx) {
    if s.picked.is_some() || tx.mods().cmd {
        s.pick(id, tx);
    } else {
        s.select(Some(id.to_owned()), tx);
    }
}

pub fn right_click(s: &mut Gallery, id: &str, at: PointerPress, tx: &mut rune::Tx) {
    if s.is_sample() {
        return;
    }
    let on = if let Some(picked) = &mut s.picked {
        if !picked.contains(id) {
            picked.clear();
            picked.insert(id.to_owned());
        }
        ContextTarget::Characters
    } else {
        ContextTarget::Character(id.to_owned())
    };
    s.open_context_menu(on, format!("card-{id}"), at, tx);
}

pub fn card(s: &Gallery, place: Place, index: usize, look: CardLook) -> El {
    let character = s.at(place);
    let id = character.id.clone();
    let hovered = s.hovered.as_ref() == Some(&id);
    let picking = s.picked.is_some();
    let picked = s.picked.as_ref().is_some_and(|picked| picked.contains(&id));
    let selected = !picking && s.selected.as_ref() == Some(&id);
    let dragged = matches!(&s.reorder, Some(Reorder::Character { id: moved, .. }) if *moved == id);
    let lifted = hovered && s.reorder.is_none();

    let frame = picture(s, character, index, look, hovered, picked);
    let (border, shadows) = if dragged {
        (
            rgba(0xffffff, 0.95),
            [
                shadow(22.0, 42.0, rgba(0x403277, 0.24)),
                ring(3.0, rgba(0x6c5ce7, 0.12)),
            ],
        )
    } else if selected || picked {
        (
            accent(),
            [
                ring(3.0, rgba(0x6c5ce7, 0.19)),
                shadow(16.0, 30.0, rgba(0x4a3a96, 0.15)),
            ],
        )
    } else if lifted {
        (
            Color::WHITE,
            [
                shadow(4.0, 8.0, rgba(0x1e1e28, 0.06)),
                shadow(20.0, 34.0, rgba(0x2f284d, 0.15)),
            ],
        )
    } else {
        (
            rgba(0xffffff, 0.55),
            [
                shadow(2.0, 4.0, rgba(0x1e1e28, 0.045)),
                shadow(12.0, 24.0, rgba(0x282341, 0.055)),
            ],
        )
    };
    let frame = shadows
        .into_iter()
        .fold(frame.border(1.0, border), El::box_shadow)
        .offset(
            0.0,
            if dragged {
                -7.0
            } else if lifted && !selected {
                -3.0
            } else {
                0.0
            },
        )
        .scale(if dragged { 1.025 } else { 1.0 });

    let (pressed, clicked, hover) = (id.clone(), id.clone(), id.clone());
    let element = pressable(
        col().w(look.width),
        format!("card-{id}"),
        character.name.as_str(),
        move |s, tx| press(s, &pressed, tx),
    )
    .on_secondary_press(move |s: &mut Gallery, at, tx| right_click(s, &clicked, at, tx))
    .on_hover_change(move |s: &mut Gallery, inside, _| {
        if inside {
            s.hovered = Some(hover.clone());
        } else if s.hovered.as_ref() == Some(&hover) {
            s.hovered = None;
        }
    })
    .opacity(if dragged { 0.74 } else { 1.0 })
    .child(frame)
    .child(info(character, !picking, look))
    .children(dragged.then(insertion_mark));
    let element = if picking {
        element.checked(picked)
    } else {
        element
    };
    if !look.reorderable {
        return element;
    }
    element
        .on_drag_payload(|_: &Gallery| Some(DragPayload::new(CardDrag)))
        .on_payload_drag_start(move |s: &mut Gallery, _, _| {
            s.popup = None;
            s.reorder = Some(Reorder::Character {
                id: id.clone(),
                slot: None,
            });
        })
        .on_payload_drag_end(|s: &mut Gallery, _, _| s.cancel_drag())
        .accepts_payload(|_: &Gallery, payload| payload.is::<CardDrag>())
        .on_payload_hover(move |s: &mut Gallery, hover, tx| {
            let Some(at) = hover.point() else { return };
            if hover.phase() == PayloadHoverPhase::Leave {
                return;
            }
            drag_over(s, index, at.x / at.w, at.y / at.h, tx);
        })
        .on_payload_drop(|s: &mut Gallery, _, _, tx| s.drop_dragged(tx))
}

/// Moves the dragged card before or behind the one under the pointer. `x` and `y` say where
/// on that card the pointer is, from 0 to 1.
fn drag_over(s: &mut Gallery, over: usize, x: f32, y: f32, tx: &mut rune::Tx) {
    let Some(Reorder::Character { id, .. }) = &s.reorder else {
        return;
    };
    let ids = s.visible_ids();
    let Some(from) = ids.iter().position(|shown| shown == id) else {
        return;
    };
    if over == from {
        return;
    }
    let columns = s.columns.get().max(1);
    let same_row = over / columns == from / columns;
    let after = if same_row { x > 0.5 } else { y > 0.5 };
    let slot = if over < from { over } else { over - 1 } + usize::from(after);
    if slot != from {
        s.drag_over(slot);
        tx.motion(QUICK);
    }
}

fn picture(
    s: &Gallery,
    character: &Character,
    index: usize,
    look: CardLook,
    hovered: bool,
    picked: bool,
) -> El {
    let cover = character.cover();
    let radius = if look.compact { 13.0 } else { 17.0 };
    /* The living contact sheet animates only the portrait that is being looked at. */
    let playing = hovered || !s.settings.living_contact;
    let image = portrait(
        s,
        character,
        cover,
        PictureSize::Card,
        look.scale,
        0.0,
        playing,
    );
    let chip = if look.compact { 18.0 } else { 20.0 };
    let edge = if look.compact { 6.0 } else { 9.0 };
    let ready = !character.is_draft();
    let status = row()
        .absolute(edge, edge)
        .size(chip, chip)
        .center()
        .radius(chip / 2.0)
        .fill(rgba(0x16171d, 0.52))
        .border(1.0, rgba(0xffffff, 0.16))
        .role("image")
        .label(if ready { "DNA ready" } else { "Needs DNA" })
        .help(if ready { "DNA ready" } else { "Needs DNA" })
        .child(status_dot(ready));
    let count = character.images.len();
    let corner = if count > 1 && s.picked.is_none() {
        cover_switch(character, cover, count)
    } else {
        text(format!("{:02}", index + 1))
            .font(font(CAPTION, 500.0))
            .color(rgba(0xffffff, 0.78))
            .text_shadow(0.0, 1.0, 5.0, rgba(0x000000, 0.5))
            .pin(None, None, Some(10.0), Some(9.0))
            .a11y_hidden()
    };
    let top_right = if s.picked.is_some() {
        Some(pick_mark(picked))
    } else {
        Some(favorite(s, character, look.compact))
    };
    el().w_full()
        .h(look.width / PORTRAIT_RATIO)
        .radius(radius)
        .fill(rgb(0xdddde5))
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .clip_rounded(radius)
                .child(image.scale(if hovered { 1.02 } else { 1.0 })),
        )
        .child(status)
        .children(top_right)
        .child(corner)
}

fn pick_mark(picked: bool) -> El {
    let mark = row()
        .pin(None, Some(10.0), Some(10.0), None)
        .size(22.0, 22.0)
        .center()
        .radius(7.0);
    if picked {
        mark.fill(accent())
            .border(1.0, accent())
            .child(icon(&CHECK, 14.0, Color::WHITE))
    } else {
        mark.fill(rgba(0x16171d, 0.5))
            .border(1.0, rgba(0xebe1cc, 0.6))
    }
}

/// Shows a button only while the pointer or the keyboard is on its card.
fn on_demand(button: El, id: &str) -> El {
    button
        .group_opacity(0.0, 1.0)
        .group_focus_within(format!("card-{id}"))
}

fn favorite(s: &Gallery, character: &Character, compact: bool) -> El {
    let is_favorite = s.is_favorite(&character.id);
    let (size, top) = if compact { (22.0, 6.0) } else { (26.0, 9.0) };
    let color = if is_favorite {
        rgb(0xfff0ac)
    } else {
        rgba(0xffffff, 0.85)
    };
    let help = if is_favorite {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    let label = if is_favorite {
        format!("Remove {} from favorites", character.name)
    } else {
        format!("Add {} to favorites", character.name)
    };
    let id = character.id.clone();
    let button = row()
        .pin(None, Some(top), Some(8.0), None)
        .size(size, size)
        .center()
        .radius(9.0);
    let button = pressable(button, "favorite", label, move |s, tx| {
        s.toggle_favorite(&id, tx)
    })
    .help(help)
    .fill(rgba(0x16171d, 0.36))
    .hover_fill(rgba(0x16171d, 0.62))
    .border(1.0, rgba(0xffffff, 0.13))
    .press_scale(0.93)
    .child(star(is_favorite, 16.0, color));
    if is_favorite {
        button
    } else {
        on_demand(button, &character.id)
    }
}

fn cover_switch(character: &Character, cover: usize, count: usize) -> El {
    let turn = |sign: &'static str, label: &'static str, forward: bool| {
        let id = character.id.clone();
        let button = row().size(23.0, 21.0).center().radius(6.0);
        pressable(button, label, label, move |s, tx| {
            s.cycle_cover(&id, forward, tx)
        })
        .help(label)
        .hover_fill(rgba(0xffffff, 0.2))
        .child(
            text(sign)
                .font(font(17.0, 400.0))
                .color(Color::WHITE)
                .a11y_hidden(),
        )
    };
    row()
        .pin(None, None, Some(10.0), Some(9.0))
        .padding(1.0)
        .gap(3.0)
        .items_center()
        .radius(8.0)
        .fill(rgba(0x1d1b25, 0.56))
        .border(1.0, rgba(0xffffff, 0.2))
        .child(turn("‹", "Previous cover portrait", false))
        .child(
            text(format!("{}/{count}", cover + 1))
                .font(font(MICRO, 400.0))
                .color(rgb(0xe4dfeb))
                .min_w(27.0)
                .align(Align::Center),
        )
        .child(turn("›", "Next cover portrait", true))
}

fn info(character: &Character, has_menu: bool, look: CardLook) -> El {
    let (name_size, title_size) = if look.compact {
        (BODY, CAPTION)
    } else {
        (15.0, BODY)
    };
    let name = text(character.name.as_str())
        .font(spaced(name_size, 690.0, -0.025).lh(name_size * 1.25))
        .color(color(character.name_color, ink()))
        .truncate();
    let title = (!character.title.is_empty()).then(|| {
        let title = text(character.title.as_str())
            .font(font(title_size, 400.0).lh(title_size * 1.35))
            .wrap_anywhere()
            .mt(3.0)
            .pb(5.0);
        title_look(title, character, rgb(0x8b8c97))
    });
    let id = character.id.clone();
    let more = has_menu.then(|| {
        let button = row()
            .absolute(0.0, 7.0)
            .size(22.0, 22.0)
            .center()
            .radius(10.0);
        let label = format!("Manage {}", character.name);
        let button = pressable(button, "more", label, move |s, tx| {
            s.select_quietly(&id, tx);
            s.manage();
        })
        .help("More actions")
        .hover_fill(rgba(0xffffff, 0.75))
        .child(icon(&MORE, 16.0, rgb(0x757682)).group_color(ink()));
        on_demand(button, &character.id)
    });
    row()
        .w_full()
        .pt(10.0)
        .px(3.0)
        .gap(4.0)
        .child(col().grow(1.0).min_w(0.0).child(name).children(title))
        .child(el().w(22.0).children(more))
}
