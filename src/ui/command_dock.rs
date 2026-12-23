//! The bar at the bottom with search, filters, sorting, views and the choice of several.

use rune::{Align, Color, El, ScrollSpec, Side, col, el, row, text, text_input};

use super::icons::*;
use super::theme::*;
use super::widgets::pressable;
use super::{Metrics, popover};
use crate::gallery::{Gallery, Popup, View};
use archive::SortMode;

const SORT_MODES: [(SortMode, &str); 4] = [
    (SortMode::Recent, "Recently modified"),
    (SortMode::Custom, "Custom"),
    (SortMode::Name, "Name A-Z"),
    (SortMode::Oldest, "Oldest first"),
];

fn mode_name(mode: SortMode) -> &'static str {
    SORT_MODES
        .iter()
        .find(|(known, _)| *known == mode)
        .map_or("", |(_, name)| name)
}

pub fn view(s: &Gallery, shown: usize, metrics: &Metrics) -> El {
    let choosing = s.picked.is_some();
    let bar = row()
        .key("command-dock")
        .role("toolbar")
        .label(if choosing {
            "Selection commands"
        } else {
            "Library commands"
        })
        .min_h(58.0)
        .padding(7.0)
        .items_center()
        .radius(20.0)
        .backdrop_blur(frost(30.0, 1.8))
        .on_background_press(|_: &mut Gallery| {});
    let bar = if choosing {
        bar.fill(rgba(0x22202e, 0.92))
            .border(1.0, rgba(0xffffff, 0.18))
            .box_shadow(shadow(20.0, 60.0, rgba(0x221d34, 0.28)))
            .child(selection(s))
    } else {
        bar.fill(rgba(0xfafafd, 0.8))
            .border(1.0, rgba(0xffffff, 0.92))
            .box_shadow(shadow(20.0, 60.0, rgba(0x2b2643, 0.17)))
            .box_shadow(shadow(3.0, 12.0, rgba(0x2b2643, 0.06)))
            .child(browse(s, shown, metrics))
    };
    row()
        .pin(Some(0.0), None, Some(0.0), Some(18.0))
        .justify_center()
        .child(bar)
}

fn dock_line() -> El {
    el().size(1.0, 23.0).mx(3.0).fill(line())
}

fn browse(s: &Gallery, shown: usize, metrics: &Metrics) -> El {
    let can_choose = shown > 0 && !s.all && !s.is_sample();
    let select = pressable(
        row()
            .min_w(54.0)
            .h(39.0)
            .ml(2.0)
            .px(12.0)
            .center()
            .radius(11.0),
        "start-picking",
        "Select",
        |s, tx| s.start_picking(tx),
    )
    .help(if s.all {
        "Select within a collection"
    } else {
        "Select multiple characters"
    })
    .fill(dark_button())
    .hover_fill(rgb(0x393546))
    .disabled(!can_choose)
    .opacity(if can_choose { 1.0 } else { 0.4 })
    .child(
        text("Select")
            .font(font(CONTROL, 650.0))
            .color(Color::WHITE)
            .a11y_hidden(),
    );
    row()
        .key("browse")
        .min_h(40.0)
        .gap(3.0)
        .items_center()
        .child(search(s, metrics))
        .child(dock_line())
        .child(filter_button(s))
        .child(sort_button(s, metrics))
        .child(dock_line())
        .child(density(s))
        .child(el().size(1.0, 18.0).mx(1.0).fill(line()))
        .child(living(s))
        .child(select)
}

fn search(s: &Gallery, metrics: &Metrics) -> El {
    let width = match (metrics.small, s.query.focused) {
        (true, false) => 165.0,
        (false, false) => 210.0,
        (_, true) => 264.0,
    };
    let shortcut = (!metrics.small).then(|| {
        row()
            .px(5.0)
            .py(3.0)
            .radius(5.0)
            .fill(rgba(0xebebf1, 0.7))
            .border(1.0, rgba(0x1c1d24, 0.08))
            .child(text("Ctrl F").font(font(MICRO, 500.0)).color(rgb(0xa1a1ac)))
            .a11y_hidden()
    });
    row()
        .w(width)
        .h(40.0)
        .px(9.0)
        .gap(8.0)
        .items_center()
        .radius(12.0)
        .fill(if s.query.focused {
            rgba(0xffffff, 0.8)
        } else {
            Color::TRANSPARENT
        })
        .child(icon(&SEARCH, 16.0, rgb(0x737481)))
        .child(
            text_input(&s.query, font(BODY, 400.0))
                .key("search")
                .label("Search characters")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .no_focus_ring()
                .color(ink())
                .selection_color(selected_text())
                .placeholder("Search this archive…", muted())
                .on_edit(|s: &mut Gallery| &mut s.query)
                .on_input_change(|_: &mut Gallery, tx| tx.scroll_to_instant("library", 0.0, 0.0)),
        )
        .children(shortcut)
}

fn control(open: bool, element: El) -> El {
    let element = element.h(39.0).px(9.0).items_center().radius(11.0);
    if open {
        element.fill(rgba(0xffffff, 0.75))
    } else {
        element.hover_fill(rgba(0xffffff, 0.75))
    }
}

fn filter_button(s: &Gallery) -> El {
    let open = s.popup == Some(Popup::Filters);
    let color = if open { accent() } else { rgb(0x70717d) };
    let lit = if open { accent() } else { ink() };
    let count = s.filters.count();
    let badge = (count > 0).then(|| {
        row()
            .min_w(15.0)
            .h(15.0)
            .px(4.0)
            .center()
            .radius(5.0)
            .fill(accent())
            .child(
                text(count.to_string())
                    .font(font(MICRO, 600.0))
                    .color(Color::WHITE),
            )
    });
    let button = control(open, row().gap(7.0));
    let button = if open {
        button.fill(accent_soft())
    } else {
        button
    };
    pressable(button, "filter-button", "Filter", |s, tx| {
        s.open_popup(Popup::Filters, "dna-All", tx);
    })
    .expanded(open)
    .child(icon(&SLIDERS, 14.0, color).group_color(lit))
    .child(
        text("Filter")
            .font(font(BODY, 400.0))
            .color(color)
            .group_color(lit)
            .a11y_hidden(),
    )
    .children(badge)
}

fn sort_button(s: &Gallery, metrics: &Metrics) -> El {
    let open = s.popup == Some(Popup::Sort);
    let name = mode_name(s.sort);
    let word = (!metrics.small).then(|| text("Sort").font(font(BODY, 400.0)).color(faint()));
    let button = control(
        open,
        row()
            .gap(5.0)
            .min_w(if metrics.small { 118.0 } else { 142.0 }),
    );
    pressable(button, "sort-button", format!("Sort: {name}"), |s, tx| {
        let chosen = format!("sort-{}", mode_name(s.sort));
        s.open_popup(Popup::Sort, &chosen, tx);
    })
    .expanded(open)
    .children(word)
    .child(
        text(name)
            .font(font(BODY, 500.0))
            .color(rgb(0x666774))
            .group_color(ink())
            .a11y_hidden(),
    )
    .child(el().grow(1.0))
    .child(icon(&CHEVRON, 12.0, muted()).rotate(if open {
        std::f32::consts::PI
    } else {
        0.0
    }))
}

fn density(s: &Gallery) -> El {
    let views = [
        (View::Cards, &GRID, "Comfortable grid"),
        (View::Compact, &COLUMNS, "Compact grid"),
        (View::Table, &LIST, "Compact list"),
    ];
    let buttons = views.map(|(view, shape, label)| {
        let active = s.view == view;
        let color = if active { accent() } else { muted() };
        let mark = active.then(|| {
            el().key("density-mark")
                .matched("density-mark")
                .matched_in_place()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(9.0)
                .fill(Color::WHITE)
                .border(1.0, rgba(0xffffff, 0.8))
                .box_shadow(shadow(2.0, 7.0, rgba(0x2d2745, 0.1)))
        });
        pressable(
            row().size(30.0, 35.0).center().radius(9.0),
            label,
            label,
            move |s, tx| {
                s.view = view;
                tx.scroll_to_instant("library", 0.0, 0.0);
            },
        )
        .help(label)
        .checked(active)
        .press_scale(0.9)
        .children(mark)
        .child(icon(shape, 14.0, color))
    });
    row()
        .padding(2.0)
        .gap(1.0)
        .radius(11.0)
        .fill(rgba(0xe4e3eb, 0.62))
        .children(buttons)
}

fn living(s: &Gallery) -> El {
    let on = s.settings.living_contact;
    let label = "Living contact sheet";
    let button = pressable(
        row().size(30.0, 35.0).center().radius(9.0),
        label,
        label,
        |s, tx| {
            s.change_settings(tx, |settings| {
                settings.living_contact = !settings.living_contact
            });
        },
    )
    .help("Living contact sheet: animate the focused portrait")
    .checked(on)
    .press_scale(0.9)
    .child(icon(&MOTION, 14.0, if on { accent() } else { muted() }));
    if on {
        button
            .fill(accent_soft())
            .box_shadow(inner_ring(1.0, rgba(0x6c5ce7, 0.12)))
    } else {
        button
    }
}

fn selection(s: &Gallery) -> El {
    let count = s.picked.as_ref().map_or(0, |picked| picked.len());
    let pale = rgb(0xddd9e7);
    let button = |key: &str, label: &str, press: super::widgets::Press| {
        pressable(
            row().h(36.0).px(11.0).gap(5.0).center().radius(10.0),
            key,
            label,
            press,
        )
        .hover_fill(rgba(0xffffff, 0.09))
    };
    let words = |label: &str| {
        text(label)
            .font(font(BODY, 400.0))
            .color(pale)
            .group_color(Color::WHITE)
            .a11y_hidden()
    };
    let summary = row()
        .min_w(92.0)
        .pl(6.0)
        .pr(10.0)
        .gap(5.0)
        .items_baseline()
        .child(
            text(count.to_string())
                .font(spaced(17.0, 650.0, -0.04))
                .color(Color::WHITE),
        )
        .child(
            text("selected")
                .font(font(READING, 400.0))
                .color(rgb(0xb8b5c4)),
        );
    let delete = button("delete-picked", "Delete", |s, tx| s.ask_delete(tx))
        .disabled(count == 0)
        .opacity(if count == 0 { 0.35 } else { 1.0 })
        .child(icon(&TRASH, 13.0, pale).group_color(Color::WHITE))
        .child(words("Delete"));
    let done = button("stop-picking", "Done", |s, _| s.picked = None)
        .ml(3.0)
        .fill(Color::WHITE)
        .hover_fill(rgb(0xeeebf5))
        .child(
            text("Done")
                .font(font(BODY, 680.0))
                .color(rgb(0x292632))
                .a11y_hidden(),
        );
    row()
        .key("selection")
        .min_h(40.0)
        .px(2.0)
        .gap(5.0)
        .items_center()
        .child(summary)
        .child(
            button("pick-shown", "Select shown", |s, _| s.pick_shown())
                .child(words("Select shown")),
        )
        .child(delete)
        .child(done)
}

pub fn sort_menu(s: &Gallery) -> El {
    let rows = SORT_MODES
        .into_iter()
        .filter(|(mode, _)| !s.all || *mode != SortMode::Custom);
    let rows = rows.map(|(mode, name)| {
        let chosen = s.sort == mode;
        let color = if chosen { accent() } else { rgb(0x6f707c) };
        let row = row()
            .w_full()
            .h(33.0)
            .px(9.0)
            .items_center()
            .justify_between()
            .radius(9.0);
        pressable(row, format!("sort-{name}"), name, move |s, tx| {
            s.set_sort(mode, tx)
        })
        .role("option")
        .checked(chosen)
        .hover_fill(rgb(0xeeecf5))
        .child(
            text(name)
                .font(font(BODY, 400.0))
                .color(color)
                .group_color(if chosen { accent() } else { ink() })
                .a11y_hidden(),
        )
        .children(chosen.then(|| icon(&CHECK, 13.0, accent())))
    });
    popover(190.0, 16.0)
        .role("listbox")
        .focus_group()
        .focus_return("sort-button")
        .label("Sort characters")
        .padding(7.0)
        .anchored("sort-button", Side::Top, Align::End, 12.0)
        .children(rows)
}

fn group(label: &str, content: El) -> El {
    col()
        .w_full()
        .pt(13.0)
        .px(14.0)
        .pb(15.0)
        .gap(9.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(
            text(label)
                .font(spaced(CAPTION, 500.0, 0.12))
                .color(faint()),
        )
        .child(content)
}

fn text_button(key: &str, label: &str, on: bool, press: super::widgets::Press) -> El {
    pressable(row().py(6.0), key, label, press)
        .disabled(!on)
        .opacity(if on { 1.0 } else { 0.4 })
        .child(
            text(label)
                .font(font(BODY, 400.0))
                .color(accent())
                .a11y_hidden(),
        )
}

pub fn filters(s: &Gallery) -> El {
    let count = s.visible().len();
    let head = row()
        .w_full()
        .h(42.0)
        .px(14.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(
            text("FILTER ARCHIVE")
                .font(spaced(CAPTION, 500.0, 0.13))
                .color(muted()),
        )
        .child(text_button(
            "clear-filters",
            "Clear all",
            s.filters.count() > 0,
            |s, _| {
                s.clear_filters();
            },
        ));
    let choice = |label: &'static str, without: bool| {
        let active = s.filters.without_dna == without;
        let color = if active { ink() } else { muted() };
        let button = row().grow(1.0).h(30.0).center().radius(7.0);
        let button = pressable(button, format!("dna-{label}"), label, move |s, _| {
            s.filters.without_dna = without;
        })
        .checked(active)
        .child(
            text(label)
                .font(font(BODY, 400.0))
                .color(color)
                .group_color(ink())
                .a11y_hidden(),
        );
        if active {
            button
                .fill(Color::WHITE)
                .box_shadow(shadow(2.0, 6.0, rgba(0x1e1e28, 0.06)))
        } else {
            button
        }
    };
    let dna = row()
        .w_full()
        .padding(2.0)
        .radius(9.0)
        .border(1.0, line())
        .child(choice("All", false))
        .child(choice("No DNA", true));
    let favorites = s.filters.favorites;
    let check = row().size(17.0, 17.0).center().radius(5.0);
    let check = if favorites {
        check.fill(accent()).child(icon(&CHECK, 12.0, Color::WHITE))
    } else {
        check.fill(Color::WHITE).border(1.0, rgb(0xcfced8))
    };
    let label = "Favorites only";
    let record = pressable(
        row().h(29.0).gap(9.0).items_center(),
        "only-favorites",
        label,
        |s, _| {
            s.filters.favorites = !s.filters.favorites;
        },
    )
    .role("checkbox")
    .checked(favorites)
    .child(check)
    .child(
        text(label)
            .font(font(BODY, 400.0))
            .color(rgb(0x62636f))
            .a11y_hidden(),
    );
    let tags = s.available_tags();
    let tags = if tags.is_empty() {
        text("No tags in this collection")
            .font(font(BODY, 400.0))
            .color(muted())
    } else {
        let chips = tags.into_iter().map(|name| {
            let active = s.filters.tags.contains(&name);
            let label = format!("#{name}");
            let chip = row().max_w_full().px(7.0).py(5.0).radius(7.0);
            let (fill, color) = if active {
                (accent_soft(), rgb(0x5d4dc1))
            } else {
                (rgb(0xefedf4), rgb(0x7c768c))
            };
            pressable(chip, format!("tag-{name}"), label.as_str(), move |s, _| {
                if !s.filters.tags.remove(&name) {
                    s.filters.tags.insert(name.clone());
                }
            })
            .role("checkbox")
            .checked(active)
            .fill(fill)
            .child(
                text(label)
                    .font(font(BODY, 400.0))
                    .color(color)
                    .truncate()
                    .a11y_hidden(),
            )
        });
        col()
            .w_full()
            .max_h(132.0)
            .scroll(ScrollSpec::default())
            .child(row().w_full().flex_wrap().gap(6.0).children(chips))
    };
    let matches = format!("{count} match{}", if count == 1 { "" } else { "es" });
    let foot = row()
        .w_full()
        .h(42.0)
        .px(14.0)
        .items_center()
        .justify_between()
        .corners([0.0, 0.0, 18.0, 18.0])
        .fill(rgb(0xf4f3f8))
        .child(text(matches).font(font(CAPTION, 400.0)).color(muted()))
        .child(text_button("close-filters", "Done", true, |s, _| {
            s.close_popup()
        }));
    popover(330.0, 18.0)
        .role("dialog")
        .focus_return("filter-button")
        .label("Archive filters")
        .anchored("filter-button", Side::Top, Align::End, 12.0)
        .child(head)
        .child(group("DNA STATUS", dna))
        .child(group("RECORD", record))
        .child(group("TAGS", tags))
        .child(foot)
}
