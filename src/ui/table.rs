//! The characters as a compact list.

use rune::{Align, Color, El, GridTrack, Side, el, row, text};

use super::card::{color, press, right_click, title_look};
use super::icons::*;
use super::portrait::portrait;
use super::theme::*;
use super::widgets::{pressable, tag};
use super::{Metrics, popover};
use crate::gallery::{Gallery, PictureSize, Place};

pub const ROW: f32 = 62.0;

fn grid(element: El) -> El {
    element
        .grid_columns(&[
            GridTrack::fixed(48.0),
            GridTrack::new(140.0, 1.0),
            GridTrack::new(90.0, 0.7),
            GridTrack::fixed(84.0),
            GridTrack::fixed(26.0),
        ])
        .gaps(0.0, 10.0)
        .items_center()
}

pub fn header() -> El {
    let heading = |label: &str| text(label).font(spaced(MICRO, 700.0, 0.04)).color(faint());
    grid(row().w_full().px(13.0).py(10.0))
        .child(heading("PORTRAIT"))
        .child(heading("CHARACTER"))
        .child(heading("TAGS"))
        .child(heading("STATUS"))
        .child(el())
}

pub fn character_row(s: &Gallery, place: Place, scale: f32) -> El {
    let character = s.at(place);
    let id = character.id.clone();
    let picked = s.picked.as_ref().is_some_and(|picked| picked.contains(&id));
    let selected = s.picked.is_none() && s.selected.as_ref() == Some(&id);
    let hover = id.clone();
    let avatar = el()
        .key(format!("avatar-{id}"))
        .size(36.0, 43.0)
        .radius(9.0)
        .fill(rgb(0xe2e0e8))
        .on_hover_change(move |s: &mut Gallery, inside, _| {
            if inside {
                s.hovered = Some(hover.clone());
            } else if s.hovered.as_ref() == Some(&hover) {
                s.hovered = None;
            }
        })
        .child(portrait(
            s,
            character,
            character.cover(),
            PictureSize::Thumb,
            scale,
            9.0,
            true,
        ));
    let title = if character.title.is_empty() {
        "Uncatalogued character"
    } else {
        character.title.as_str()
    };
    let name = rune::col()
        .min_w(0.0)
        .gap(4.0)
        .child(
            text(character.name.as_str())
                .font(font(READING, 680.0))
                .color(color(character.name_color, ink()))
                .truncate(),
        )
        .child(title_look(
            text(title).font(font(BODY, 400.0)).truncate(),
            character,
            rgb(0x8b8c97),
        ));
    let tags = row()
        .gap(4.0)
        .flex_wrap()
        .children(character.tags.iter().take(2).map(|name| tag(name)));
    let ready = !character.is_draft();
    let status = row()
        .gap(4.0)
        .items_center()
        .children(ready.then(|| icon(&CHECK, 12.0, sage())))
        .child(
            text(if ready { "READY" } else { "DRAFT" })
                .font(font(BODY, 600.0))
                .color(if ready { sage() } else { faint() }),
        );
    let favorite = s.is_favorite(&id);
    let gold = if favorite {
        rgb(0xa48525)
    } else {
        rgb(0xb0afb9)
    };
    let (pressed, clicked) = (id.clone(), id.clone());
    let element =
        grid(row().w_full().min_h(ROW).px(13.0).py(7.0)).border_sides([1.0, 0.0, 0.0, 0.0], line());
    let element = pressable(
        element,
        format!("card-{id}"),
        character.name.as_str(),
        move |s, tx| {
            press(s, &pressed, tx);
        },
    )
    .on_secondary_press(move |s: &mut Gallery, at, _| right_click(s, &clicked, at.x, at.y))
    .child(avatar)
    .child(name)
    .child(tags)
    .child(status)
    .child(star(favorite, 16.0, gold));
    if picked {
        element.fill(accent_soft()).box_shadow(rune::Shadow {
            x: 3.0,
            ..inner_ring(0.0, accent())
        })
    } else if selected {
        element.fill(rgba(0xffffff, 0.8))
    } else {
        element.hover_fill(rgba(0xffffff, 0.8))
    }
}

/// The larger portrait beside the one under the pointer.
pub fn preview(s: &Gallery, metrics: &Metrics) -> Option<El> {
    let character = s.character(s.hovered.as_deref()?)?;
    let variant = character.cover();
    s.picture(character, variant, PictureSize::Card, metrics.scale)?;
    Some(
        popover(220.0, 16.0)
            .key("list-preview")
            .h(220.0 / 0.86)
            .fill(rgb(0xeeeeee))
            .border(1.0, Color::WHITE)
            .inert()
            .anchored(
                format!("avatar-{}", character.id),
                Side::Right,
                Align::Center,
                14.0,
            )
            .child(portrait(
                s,
                character,
                variant,
                PictureSize::Card,
                metrics.scale,
                16.0,
                true,
            )),
    )
}
