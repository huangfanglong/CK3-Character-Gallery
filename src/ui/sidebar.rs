//! Search, collections and the way to everything that is not a character.

use std::collections::HashSet;

use rune::{Color, DragPayload, El, PayloadHoverPhase, ScrollSpec, col, el, row, text, text_input};

use super::icons::*;
use super::theme::*;
use super::widgets::{divider, icon_button, new_record, pressable, slim_scroll_bar};
use super::{Metrics, chrome};
use crate::gallery::{ContextTarget, Dialog, Focus, Gallery, Popup, Reorder};

/// The width in the smallest window, where not every hint has room.
const SMALLEST: f32 = 205.0;
const ROW: f32 = 47.0;
const GAP: f32 = 2.0;

pub fn view(s: &Gallery, metrics: &Metrics) -> El {
    let panel = col()
        .key("sidebar")
        .w_full()
        .h_full()
        .pt(17.0)
        .px(11.0)
        .pb(11.0)
        .radius(22.0)
        .fill(rgba(0xf9f9fc, 0.8))
        .border(1.0, rgba(0xffffff, 0.85))
        .box_shadow(shadow(8.0, 32.0, rgba(0x232132, 0.04)))
        .box_shadow(inner_ring(1.0, rgba(0x1c1d24, 0.025)))
        .child(brand())
        .child(
            new_record("new-character", &PLUS, "New character", |s, tx| {
                chrome::leave_all(s, tx);
                s.new_character(None, None);
            })
            .justify_start()
            .mx(3.0)
            .mt(22.0)
            .mb(17.0)
            .child(el().grow(1.0))
            .children((metrics.sidebar > SMALLEST).then(|| {
                text("Ctrl N")
                    .font(font(MICRO, 500.0))
                    .color(rgb(0xa6a5b1))
                    .a11y_hidden()
            })),
        )
        .child(library_rows(s))
        .child(heading(s))
        .child(search(s))
        .child(collections(s))
        .child(bottom(metrics));
    col()
        .w(metrics.sidebar)
        .h_full()
        .pl(10.0)
        .py(10.0)
        .child(panel)
}

fn brand() -> El {
    let dot = el()
        .absolute(27.0, -2.0)
        .size(9.0, 9.0)
        .radius(4.5)
        .fill(rgb(0x8477ff))
        .box_shadow(ring(2.0, rgb(0xf8f8fb)));
    let seal = row()
        .size(34.0, 38.0)
        .center()
        .radius(11.0)
        .fill(ink())
        .box_shadow(shadow(5.0, 12.0, rgba(0x1c1d24, 0.16)))
        .child(
            text("B")
                .font(spaced(20.0, 760.0, -0.06))
                .color(Color::WHITE),
        )
        .child(dot);
    let about = text("CHARACTER ARCHIVE")
        .font(spaced(MICRO, 750.0, 0.13))
        .color(faint());
    let names = col()
        .shrink()
        .min_w(0.0)
        .child(
            text("Bloodline")
                .font(spaced(17.0, 740.0, -0.045))
                .color(ink()),
        )
        .child(about.wrap().mt(2.0));
    row()
        .min_h(40.0)
        .px(7.0)
        .gap(10.0)
        .items_center()
        .child(seal)
        .child(names)
}

fn library_rows(s: &Gallery) -> El {
    let all: usize = s.collections.iter().map(|c| c.characters.len()).sum();
    let known: HashSet<&str> = s.settings.favorites.iter().map(String::as_str).collect();
    let characters = s.collections.iter().flat_map(|c| &c.characters);
    let favorites = characters.filter(|c| known.contains(c.id.as_str())).count();
    let nav = |key: &str, shape, label: &str, count: usize, active: bool| {
        let color = if active { ink() } else { rgb(0x6f707c) };
        let item = row()
            .w_full()
            .h(36.0)
            .px(9.0)
            .gap(7.0)
            .items_center()
            .radius(10.0);
        let item = item
            .child(icon(shape, 15.0, muted()).mr(4.0))
            .child(
                text(label)
                    .font(font(CONTROL, 400.0))
                    .color(color)
                    .group_color(ink())
                    .grow(1.0)
                    .a11y_hidden(),
            )
            .child(
                text(count.to_string())
                    .font(font(CAPTION, 600.0))
                    .color(rgb(0xa1a1ad)),
            );
        let item = if active {
            item.fill(Color::WHITE)
                .box_shadow(shadow(2.0, 8.0, rgba(0x1e1e28, 0.05)))
        } else {
            item.hover_fill(rgba(0xffffff, 0.62))
        };
        (key.to_owned(), label.to_owned(), item)
    };
    let everything = s.all && s.filters.count() == 0;
    let (key, label, item) = nav("nav-all", &GRID, "All characters", all, everything);
    let first = pressable(item, key, label, |s, tx| s.show_all(tx));
    let (key, label, item) = nav(
        "nav-favorites",
        &STAR,
        "Favorites",
        favorites,
        s.filters.favorites,
    );
    let second = pressable(item, key, label, |s, _| {
        s.filters.favorites = !s.filters.favorites
    });
    col()
        .px(3.0)
        .pb(15.0)
        .gap(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(first)
        .child(second)
}

fn heading(s: &Gallery) -> El {
    let picked = s
        .picked_collections
        .as_ref()
        .map(|picked| picked.len())
        .filter(|&n| n > 0);
    let style = spaced(MICRO, 760.0, 0.12);
    let label = row()
        .grow(1.0)
        .items_center()
        .gap(5.0)
        .child(text("COLLECTIONS").font(style).color(faint()).grow(1.0))
        .child(
            text(s.collections.len().to_string())
                .font(style)
                .color(faint())
                .mr(3.0),
        )
        .children(picked.map(|count| {
            row()
                .min_w(16.0)
                .h(16.0)
                .px(4.0)
                .center()
                .radius(5.0)
                .fill(accent_soft())
                .child(
                    text(count.to_string())
                        .font(font(MICRO, 650.0))
                        .color(accent()),
                )
        }));
    let rename = icon_button(
        "rename-collection-button",
        &EDIT,
        25.0,
        "Rename selected collection",
        |s, tx| {
            chrome::leave_all(s, tx);
            s.rename_collection_dialog();
        },
    )
    .disabled(s.is_sample())
    .opacity(if s.is_sample() { 0.4 } else { 1.0 });
    let add = icon_button("new-collection", &PLUS, 25.0, "New collection", |s, _| {
        s.dialog = Some(Dialog::NewCollection {
            name: Default::default(),
        });
    });
    row()
        .min_h(43.0)
        .pt(14.0)
        .px(8.0)
        .pb(5.0)
        .gap(2.0)
        .items_center()
        .child(label)
        .child(rename.radius(7.0))
        .child(add.radius(7.0))
}

fn search(s: &Gallery) -> El {
    let clear = (!s.collection_query.text.is_empty()).then(|| {
        icon_button(
            "clear-collection-search",
            &CLOSE,
            19.0,
            "Clear collection search",
            |s, tx| {
                s.collection_query.replace_text("");
                tx.focus("collection-search", false);
            },
        )
    });
    row()
        .h(33.0)
        .mx(4.0)
        .mb(7.0)
        .px(9.0)
        .gap(7.0)
        .items_center()
        .radius(10.0)
        .fill(rgba(0xe8e8ef, 0.52))
        .border(1.0, rgba(0x1c1d24, 0.065))
        .focus_within_ring(1.0, 0.0, rgba(0x6c5ce7, 0.35))
        .child(icon(&SEARCH, 13.0, rgb(0x9697a3)))
        .child(
            text_input(&s.collection_query, font(BODY, 400.0))
                .key("collection-search")
                .label("Find a collection")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .no_focus_ring()
                .color(ink())
                .selection_color(selected_text())
                .placeholder("Find a collection…", rgb(0x92939f))
                .on_edit(|s: &mut Gallery| &mut s.collection_query),
        )
        .children(clear)
}

fn collections(s: &Gallery) -> El {
    let shown = s.shown_collections();
    let draggable = s.collections.len() > 1 && !s.is_sample();
    let empty = shown.is_empty().then(|| {
        text("No collections match this search.")
            .font(font(BODY, 400.0))
            .color(muted())
            .px(10.0)
            .py(20.0)
            .wrap()
    });
    let list = col()
        .key("collection-rows")
        .w_full()
        .gap(GAP)
        .px(3.0)
        .pb(8.0)
        .children(shown.iter().map(|&index| collection(s, index, draggable)))
        .children(empty)
        .accepts_payload(|_: &Gallery, payload| payload.is::<CollectionDrag>())
        .on_payload_hover(|s: &mut Gallery, hover, tx| {
            let Some(point) = hover.point() else { return };
            if hover.phase() == PayloadHoverPhase::Leave {
                return;
            }
            let rows = s.shown_collections();
            let Some(Reorder::Collection { name, .. }) = &s.reorder else {
                return;
            };
            let Some(at) = rows.iter().position(|&i| s.collections[i].name == *name) else {
                return;
            };
            let row = ((point.y / (ROW + GAP)) as usize).min(rows.len() - 1);
            if row == at {
                return;
            }
            let after = point.y > row as f32 * (ROW + GAP) + ROW / 2.0;
            let slot = if row < at { row } else { row - 1 } + usize::from(after);
            if slot != at {
                s.drag_over(slot);
                tx.motion(QUICK);
            }
        })
        .on_payload_drop(|s: &mut Gallery, _, _, tx| s.drop_dragged(tx));
    slim_scroll_bar(
        col()
            .key("collection-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list),
    )
}

/// What a dragged collection carries. Its name is in the state.
#[derive(Clone, Debug)]
struct CollectionDrag;

fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .collect();
    letters.chars().take(2).collect::<String>().to_uppercase()
}

fn collection(s: &Gallery, index: usize, draggable: bool) -> El {
    let collection = &s.collections[index];
    let name = collection.name.clone();
    let active = !s.all && s.open == name;
    let picked = s
        .picked_collections
        .as_ref()
        .is_some_and(|picked| picked.contains(&name));
    let dragged =
        matches!(&s.reorder, Some(Reorder::Collection { name: moved, .. }) if *moved == name);
    let glyph = row()
        .size(32.0, 35.0)
        .center()
        .radius(9.0)
        .border(1.0, rgba(0x1c1d24, 0.055))
        .linear_gradient(
            2.53,
            if active {
                [(0.0, rgb(0x282631)), (1.0, rgb(0x565065))]
            } else {
                [(0.0, rgb(0xefedf5)), (1.0, rgb(0xdcd8e8))]
            },
        )
        .child(
            text(initials(&name))
                .font(font(MICRO, 750.0))
                .color(if active { Color::WHITE } else { rgb(0x6d647c) }),
        );
    let color = if active || picked {
        ink()
    } else {
        rgb(0x62636f)
    };
    let detail = if collection.characters.is_empty() {
        "Empty collection"
    } else {
        "Local collection"
    };
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(name.as_str())
                .font(font(READING, 680.0))
                .color(color)
                .group_color(ink())
                .truncate(),
        )
        .child(
            text(detail)
                .font(font(BODY, 400.0))
                .color(rgb(0xa0a0ab))
                .mt(2.0),
        );
    let count = collection.characters.len().to_string();
    let item = row()
        .w_full()
        .h(ROW)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(12.0);
    let (pressed, clicked, dropped) = (name.clone(), name.clone(), name.clone());
    let item = pressable(
        item,
        format!("collection-{name}"),
        name.as_str(),
        move |s, tx| {
            if s.picked_collections.is_some() || tx.mods().cmd {
                s.pick_collection(&pressed, tx);
            } else {
                s.show_collection(&pressed, tx);
                s.focus = Focus::Collection;
            }
        },
    )
    .on_secondary_press(move |s: &mut Gallery, at, tx| {
        if s.is_sample() {
            return;
        }
        let on = if let Some(picked) = &mut s.picked_collections {
            if !picked.contains(&clicked) {
                picked.clear();
                picked.insert(clicked.clone());
            }
            ContextTarget::Collections
        } else {
            s.show_collection(&clicked, tx);
            s.focus = Focus::Collection;
            ContextTarget::Collection(clicked.clone())
        };
        s.popup = Some(Popup::Context {
            x: at.x,
            y: at.y,
            on,
        });
    })
    .opacity(if dragged { 0.68 } else { 1.0 });
    let item = if picked {
        item.fill(accent_soft())
            .box_shadow(inner_ring(1.0, rgba(0x6c5ce7, 0.25)))
    } else if active {
        item.child(active_mark())
    } else {
        item.hover_fill(rgba(0xffffff, 0.64))
    };
    let item = item
        .child(glyph)
        .child(names)
        .child(text(count).font(font(BODY, 560.0)).color(rgb(0x9b9ca7)))
        .children(dragged.then(insertion_mark));
    if !draggable {
        return item;
    }
    item.on_drag_payload(|_: &Gallery| Some(DragPayload::new(CollectionDrag)))
        .on_payload_drag_start(move |s: &mut Gallery, _, _| {
            s.popup = None;
            s.reorder = Some(Reorder::Collection {
                name: dropped.clone(),
                slot: None,
            });
        })
        .on_payload_drag_end(|s: &mut Gallery, _, _| s.cancel_drag())
}

/// The white card behind the open collection. It glides to the next one.
fn active_mark() -> El {
    el().key("collection-mark")
        .matched("collection-mark")
        .matched_in_place()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(12.0)
        .fill(Color::WHITE)
        .border(1.0, rgba(0xffffff, 0.8))
        .box_shadow(shadow(3.0, 12.0, rgba(0x1e1e28, 0.065)))
        .child(
            el().absolute(-3.0, (ROW - 19.0) / 2.0)
                .size(3.0, 19.0)
                .radius(1.5)
                .fill(accent()),
        )
}

/// The glowing slit beside whatever is being dragged.
pub fn insertion_mark() -> El {
    el().pin(Some(-6.0), Some(3.0), None, Some(3.0))
        .w(3.0)
        .radius(1.5)
        .linear_gradient(
            std::f32::consts::PI,
            [
                (0.0, rgba(0xffffff, 0.9)),
                (0.45, rgb(0x9b8cff)),
                (1.0, rgba(0x6c5ce7, 0.25)),
            ],
        )
        .box_shadow(shadow(0.0, 8.0, rgb(0xa99cff)))
        .box_shadow(shadow(0.0, 20.0, rgba(0x6c5ce7, 0.65)))
}

fn bottom(metrics: &Metrics) -> El {
    let link = |key: &str, shape, label: &str, press: super::widgets::Press| {
        let is_narrow = metrics.sidebar < 235.0;
        let words = if is_narrow {
            label.trim_end_matches(" collection")
        } else {
            label
        };
        pressable(
            row().px(3.0).py(5.0).gap(4.0).items_center().radius(7.0),
            key,
            label,
            press,
        )
        .hover_fill(rgba(0xffffff, 0.6))
        .child(icon(shape, 11.0, muted()).group_color(ink()))
        .child(
            text(words)
                .font(font(CAPTION, 400.0))
                .color(muted())
                .group_color(ink())
                .a11y_hidden(),
        )
    };
    let links = row()
        .w_full()
        .justify_between()
        .child(link("import", &DOWNLOAD, "Import collection", |s, tx| {
            s.choose_import(tx)
        }))
        .child(link("export", &ARROW, "Export collection", |s, tx| {
            chrome::leave_all(s, tx);
            s.choose_export(tx);
        }));
    let pulse = el()
        .size(7.0, 7.0)
        .radius(3.5)
        .fill(rgb(0x62ae83))
        .box_shadow(ring(4.0, rgba(0x62ae83, 0.1)));
    let note = row()
        .min_h(38.0)
        .px(8.0)
        .pt(9.0)
        .gap(9.0)
        .items_center()
        .child(pulse)
        .child(text("@HUANGFANGLONG").font(mono(BODY)).color(rgb(0x888995)));
    col()
        .w_full()
        .gap(8.0)
        .pt(6.0)
        .child(links)
        .child(divider())
        .child(note)
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn a_collection_is_marked_with_its_initials() {
        assert_eq!(initials("The Court of Oddities"), "TC");
        assert_eq!(initials("  österreich "), "Ö");
        assert_eq!(initials(""), "");
    }
}
