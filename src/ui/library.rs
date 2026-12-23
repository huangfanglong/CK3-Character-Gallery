//! The page with the characters of the open collection.

use std::f32::consts::PI;

use rune::{
    Align, El, GrowthSpec, PayloadHoverPhase, ScrollSpec, Tx, col, el, row, text, text_input,
};

use super::card::{CardDrag, CardLook, card};
use super::icons::*;
use super::theme::*;
use super::widgets::{eyebrow, new_record, outline_button, pressable, slim_scroll_bar};
use super::{Metrics, chrome, command_dock, comparison, table};
use crate::gallery::{ArchiveState, Gallery, Rename, Reorder, View};
use archive::MAX_NAME_LENGTH;

pub fn view(s: &Gallery, metrics: &Metrics) -> El {
    let visible: std::rc::Rc<[crate::gallery::Place]> = s.visible().into();
    let compared = !s.compared().is_empty();
    let content = if s.archive == ArchiveState::Opening {
        el()
    } else if visible.is_empty() {
        empty(s)
    } else if s.view == View::Table {
        let count = visible.len();
        let (keys, rows) = (visible.clone(), visible.clone());
        let scale = metrics.scale;
        col()
            .key("list")
            .w_full()
            .radius(16.0)
            .clip_rounded(16.0)
            .fill(rgba(0xffffff, 0.4))
            .border(1.0, line())
            .child(table::header())
            .child(
                col()
                    .key("rows")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        count,
                        table::ROW,
                        move |s: &Gallery, index| format!("card-{}", s.at(keys[index]).id).into(),
                        move |s: &Gallery, index| table::character_row(s, rows[index], scale),
                    ),
            )
    } else {
        grid(s, visible.clone(), metrics)
    };
    let page = col()
        .key("library")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(metrics.margin)
        .pb(if compared { 196.0 } else { 122.0 })
        .scroll(ScrollSpec::default())
        .on_background_press(|s: &mut Gallery, tx: &mut Tx| {
            if s.selected.is_some() {
                s.close_quick_look(tx);
            }
        })
        .child(aura())
        .child(top_bar(s))
        .child(banners(s))
        .child(heading(s, metrics))
        .child(toolbar(s, visible.len()))
        .child(content)
        .child(footer());
    let page = if s.reorder.is_some() {
        drop_at_the_end(page)
    } else {
        page
    };
    col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(slim_scroll_bar(page))
        .children(
            (s.view == View::Table)
                .then(|| table::preview(s, metrics))
                .flatten(),
        )
        .children(comparison::tray(s, metrics))
        .child(command_dock::view(s, visible.len(), metrics))
}

/// The empty space below the last row means the end of the list as well.
fn drop_at_the_end(page: El) -> El {
    page.accepts_payload(|_: &Gallery, payload| payload.is::<CardDrag>())
        .on_payload_hover(|s: &mut Gallery, hover, tx| {
            let (Some(at), Some(Reorder::Character { .. })) = (hover.point(), &s.reorder) else {
                return;
            };
            if hover.phase() == PayloadHoverPhase::Leave {
                return;
            }
            let point = (at.window_x, at.window_y);
            let last = s.visible_ids().pop().unwrap_or_default();
            tx.read_layout(format!("card-{last}"), move |s: &mut Gallery, rect, tx| {
                let Some([x, y, width, height]) = rect else {
                    return;
                };
                let below = point.1 > y + height;
                let beside = point.1 >= y && point.0 > x + width;
                let end = s.visible_ids().len().saturating_sub(1);
                let there = s.reorder.as_ref().and_then(|r| r.character_slot());
                if (below || beside) && there.is_some_and(|(_, slot)| slot != end) {
                    s.drag_over(end);
                    tx.motion(QUICK);
                }
            });
        })
        .on_payload_drop(|s: &mut Gallery, _, _, tx| s.drop_dragged(tx))
}

fn grid(s: &Gallery, visible: std::rc::Rc<[crate::gallery::Place]>, metrics: &Metrics) -> El {
    let compact = s.view == View::Compact;
    let (least, row_gap, gap) = match (compact, metrics.large, metrics.small) {
        (true, ..) => (116.0, 18.0, 11.0),
        (false, true, _) => (230.0, 30.0, 22.0),
        (false, _, true) => (180.0, 27.0, 19.0),
        _ => (210.0, 27.0, 19.0),
    };
    let width = metrics.main_width() - 2.0 * metrics.margin;
    let columns = (((width + gap) / (least + gap)) as usize).max(1);
    s.columns.set(columns);
    let look = CardLook {
        width: ((width - gap * (columns - 1) as f32) / columns as f32).floor(),
        compact,
        scale: metrics.scale,
        reorderable: visible.len() > 1 && s.can_reorder_characters(),
    };
    let (count, keys) = (visible.len(), visible.clone());
    col()
        .key("cards")
        .w_full()
        .gaps(row_gap, gap)
        .virtual_grid(
            count,
            (look.width, look.height()),
            move |s: &Gallery, index| format!("card-{}", s.at(keys[index]).id).into(),
            move |s: &Gallery, index| card(s, visible[index], index, look),
        )
        .virtual_grid_cols(columns)
}

/// The soft violet and apricot light at the top right.
fn aura() -> El {
    let light = |center, radius, stops| {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radial_gradient(center, rune::RadialRadius(radius), stops)
    };
    let violet = [(0.0, rgba(0x8f7bff, 0.18)), (0.58, rgba(0x8f7bff, 0.0))];
    let apricot = [(0.0, rgba(0xffb48b, 0.15)), (0.52, rgba(0xffb48b, 0.0))];
    el().pin(None, Some(-120.0), Some(-90.0), None)
        .size(620.0, 380.0)
        .child(light([0.4, 0.45], [526.0, 295.0], violet))
        .child(light([0.72, 0.38], [631.0, 333.0], apricot))
        .inert()
}

/// What is open: a collection, or everything.
fn place_name(s: &Gallery) -> String {
    if s.all {
        "All characters".into()
    } else {
        s.open.clone()
    }
}

fn top_bar(s: &Gallery) -> El {
    let style = spaced(MICRO, 500.0, 0.12);
    row()
        .w_full()
        .h(62.0)
        .gap(8.0)
        .items_center()
        .sticky_top(0.0)
        .linear_gradient(
            PI,
            [
                (0.0, canvas()),
                (0.72, canvas()),
                (1.0, rgba(0xf1f1f5, 0.0)),
            ],
        )
        .child(text("ARCHIVE").font(style).color(rgb(0xa0a1ab)))
        .child(text("/").font(style).color(rgb(0xb4b3be)))
        .child(
            text(place_name(s).to_uppercase())
                .font(font(BODY, 600.0))
                .color(rgb(0x6c6d78))
                .truncate(),
        )
}

fn banners(s: &Gallery) -> El {
    let banner = |fill: u32, border: u32| {
        row()
            .w_full()
            .mt(12.0)
            .px(12.0)
            .py(10.0)
            .gap(9.0)
            .items_center()
            .radius(12.0)
            .fill(rgb(fill))
            .border(1.0, rgb(border))
    };
    let warning = s.warning.as_ref().map(|warning| {
        banner(0xf7eedc, 0xdec89f)
            .role("status")
            .child(icon(&WARNING, 15.0, rgb(0x82673a)))
            .child(
                text(warning.as_str())
                    .font(font(CAPTION, 400.0))
                    .color(rgb(0x82673a))
                    .wrap()
                    .shrink(),
            )
    });
    let sample = (s.is_sample() && s.archive == ArchiveState::Open).then(|| {
        let words = row()
            .grow(1.0)
            .gap(10.0)
            .items_center()
            .child(
                text("PREVIEW COLLECTION")
                    .font(spaced(MICRO, 700.0, 0.1))
                    .color(rgb(0x6654c4)),
            )
            .child(
                text("This is a visual sample of the new archive experience.")
                    .font(font(CAPTION, 400.0))
                    .color(rgb(0x665a8f)),
            );
        let label = "Start with an empty gallery";
        let start = pressable(
            row().gap(4.0).items_center(),
            "start-empty",
            label,
            |s, tx| {
                s.start_empty(tx);
            },
        )
        .child(
            text(label)
                .font(font(CAPTION, 400.0))
                .color(rgb(0x6654c4))
                .a11y_hidden(),
        )
        .child(icon(&ARROW, 13.0, rgb(0x6654c4)));
        banner(0xede9fa, 0xddd6f4)
            .mt(20.0)
            .child(words)
            .child(start)
    });
    col().w_full().children(warning).children(sample)
}

fn heading(s: &Gallery, metrics: &Metrics) -> El {
    let number = if s.all {
        "ALL".to_owned()
    } else {
        format!("{:02}", s.open_index().map_or(0, |index| index + 1))
    };
    let kind = if s.is_sample() && s.archive == ArchiveState::Open {
        "DESIGN PREVIEW"
    } else {
        "CHARACTER ARCHIVE"
    };
    let size = (metrics.width * 0.03).clamp(33.0, 45.0);
    let style = spaced(size, 660.0, -0.055).lh(size * 1.04);
    let (title, detail) = match &s.rename {
        Some(Rename::Collection { edit, .. }) => (title_field(edit, style), rename_hint()),
        _ => (title_text(s, style, size), subtitle(s)),
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            row()
                .gap(7.0)
                .mb(9.0)
                .items_center()
                .child(el().size(14.0, 2.0).radius(1.0).fill(accent()))
                .child(eyebrow(&format!("{kind} / {number}"), rgb(0x888996))),
        )
        .child(title)
        .child(detail);
    row()
        .w_full()
        .pt(30.0)
        .px(2.0)
        .pb(26.0)
        .gap(20.0)
        .items_end()
        .child(words)
        .child(
            new_record("heading-new", &PLUS, "New character", |s, tx| {
                chrome::leave_all(s, tx);
                s.new_character(None, None);
            })
            .mb(1.0),
        )
}

fn title_text(s: &Gallery, style: rune::tok::TextStyle, size: f32) -> El {
    let title = text(place_name(s))
        .key("collection-title")
        .font(style)
        .color(ink())
        .wrap_anywhere();
    if s.all || s.is_sample() {
        return title;
    }
    let label = format!("Rename collection {}", s.open);
    let button = row()
        .max_w_full()
        .self_start()
        .gap(12.0)
        .items_center()
        .radius(5.0);
    pressable(button, "rename-title", label, |s, tx| {
        s.start_rename_collection(tx)
    })
    .help("Rename collection")
    .cursor(rune::Cursor::Text)
    .child(title.shrink())
    .child(icon(&EDIT, size * 0.42, accent()).group_opacity(0.0, 1.0))
}

fn title_field(edit: &rune::TextEdit, style: rune::tok::TextStyle) -> El {
    text_input(edit, style)
        .key("rename-collection")
        .label("Collection name")
        .single_line()
        .w_full()
        .no_focus_ring()
        .color(ink())
        .selection_color(selected_text())
        .caret_color(accent())
        .max_len(MAX_NAME_LENGTH)
        .on_edit_opt(|s: &mut Gallery| match &mut s.rename {
            Some(Rename::Collection { edit, .. }) => Some(edit),
            _ => None,
        })
        .on_submit(|s: &mut Gallery, tx| s.finish_rename(tx))
        .on_focus_change(|s: &mut Gallery, focused, tx| {
            if !focused {
                s.finish_rename(tx);
            }
        })
}

fn dot() -> El {
    el().size(3.0, 3.0).radius(1.5).fill(rgb(0xb2b1bc))
}

fn rename_hint() -> El {
    let hint = |words: &str| text(words).font(font(CONTROL, 400.0)).color(rgb(0x6c6d78));
    row()
        .mt(11.0)
        .gap(8.0)
        .items_center()
        .child(hint("Enter or click elsewhere to save"))
        .child(dot())
        .child(hint("Esc to cancel"))
}

fn subtitle(s: &Gallery) -> El {
    let words = |words: String| text(words).font(font(CONTROL, 400.0)).color(rgb(0x858691));
    let query = s.query.text.as_str();
    let results = (!query.is_empty()).then(|| {
        row()
            .gap(8.0)
            .items_center()
            .child(dot())
            .child(words(format!("Results for “{query}”")))
    });
    row()
        .mt(11.0)
        .gap(8.0)
        .items_center()
        .child(words(format!("{} characters", s.shown_places().len())))
        .children(results)
}

fn toolbar(s: &Gallery, count: usize) -> El {
    let label = if s.filters.favorites {
        "Favorites"
    } else if s.filters.without_dna {
        "No DNA"
    } else {
        "All"
    };
    let query = s.query.text.as_str();
    let hint = if query.is_empty() {
        "Select a portrait for Quick Look".to_owned()
    } else {
        format!("Matching “{query}”")
    };
    let chip = row()
        .min_w(22.0)
        .h(17.0)
        .px(5.0)
        .center()
        .radius(6.0)
        .fill(rgb(0xe6e3ee))
        .child(
            text(count.to_string())
                .font(font(BODY, 400.0))
                .color(rgb(0x777282)),
        );
    row()
        .w_full()
        .min_h(43.0)
        .mb(14.0)
        .px(2.0)
        .gap(8.0)
        .items_center()
        .border_sides([1.0, 0.0, 1.0, 0.0], line())
        .child(icon(&GRID, 14.0, rgb(0x747581)))
        .child(text(label).font(font(CONTROL, 650.0)).color(rgb(0x4c4d58)))
        .child(chip)
        .child(el().grow(1.0))
        .child(
            text(hint)
                .font(font(BODY, 400.0))
                .color(rgb(0x9b9ca7))
                .truncate(),
        )
        .child(text("↗").font(font(BODY, 400.0)).color(rgb(0x9b9ca7)))
}

fn footer() -> El {
    let words = "Paste an in-game screenshot or a CK3 DNA anywhere to add an entry";
    row()
        .w_full()
        .mt(38.0)
        .pt(14.0)
        .gap(6.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(el().size(6.0, 6.0).radius(3.0).fill(rgb(0x62ae83)))
        .child(
            text(words)
                .font(spaced(MICRO, 500.0, 0.05))
                .color(rgb(0xa1a2ad)),
        )
}

fn empty(s: &Gallery) -> El {
    let copy = |words: &str| {
        text(words)
            .font(font(READING, 400.0))
            .color(muted())
            .max_w(620.0)
            .align(Align::Center)
            .wrap()
    };
    let title = |words: &str| {
        text(words)
            .font(spaced(23.0, 650.0, -0.04))
            .color(ink())
            .mt(10.0)
            .mb(9.0)
    };
    let panel = col()
        .w_full()
        .items_center()
        .px(20.0)
        .py(92.0)
        .radius(18.0)
        .fill(rgba(0xffffff, 0.25))
        .border(1.0, rgb(0xd4d1dc))
        .border_dash(4.0, 4.0)
        .child(text("⌁").font(font(50.0, 400.0)).color(rgb(0x8a809c)));
    if let ArchiveState::Failed(error) = &s.archive {
        return panel
            .role("alert")
            .child(title("Your archive could not be opened"))
            .child(copy("Another program may be using it, or an entry may be damaged. Until it opens, nothing is saved, so your characters cannot be overwritten."))
            .child(copy(error).mt(9.0).mb(20.0))
            .child(outline_button("try-again", "Try again", |s, _| s.open_archive()));
    }
    panel
        .child(title("No faces found"))
        .child(copy("Try another name or clear the filters.").mb(20.0))
        .child(outline_button(
            "clear-search",
            "Clear search and filters",
            |s, _| {
                s.query.replace_text("");
                s.clear_filters();
                s.popup = None;
            },
        ))
}
