//! The title bar with the application's menus, and the menus of a right click.

use rune::{Align, Color, El, Icon, Side, Tx, el, row, text};

use super::icons::*;
use super::theme::*;
use super::widgets::{Press, divider, pressable};
use super::{Metrics, TITLE_BAR, popover};
use crate::gallery::{ContextTarget, Dialog, Gallery, Menu, Popup, View};

pub fn bar(s: &Gallery) -> El {
    let seal = row()
        .size(20.0, 22.0)
        .center()
        .radius(6.0)
        .fill(ink())
        .child(text("B").font(font(BODY, 750.0)).color(Color::WHITE));
    let title = row()
        .items_center()
        .gap(8.0)
        .child(seal)
        .child(
            text("Bloodline")
                .font(spaced(CONTROL, 740.0, -0.03))
                .color(ink()),
        )
        .child(
            text("CHARACTER ARCHIVE")
                .font(spaced(MICRO, 700.0, 0.12))
                .color(faint()),
        );
    let menus = [
        (Menu::File, "File"),
        (Menu::Edit, "Edit"),
        (Menu::View, "View"),
        (Menu::Help, "Help"),
    ];
    let menus = menus.map(|(menu, name)| {
        let open = s.popup == Some(Popup::Menu(menu));
        let color = if open { ink() } else { muted() };
        let button = row().min_w(44.0).h_full().px(8.0).center().radius(6.0);
        let button = pressable(button, format!("menu-{name}"), name, move |s, tx| {
            s.open_popup(Popup::Menu(menu), "menu-row-0", tx);
        })
        .expanded(open)
        .no_window_drag()
        .hover_fill(rgb(0xeae8f0))
        .child(
            text(name)
                .font(font(CAPTION, 400.0))
                .color(color)
                .group_color(ink())
                .a11y_hidden(),
        );
        if open {
            button.fill(rgb(0xeae8f0))
        } else {
            button
        }
    });
    row()
        .key("chrome")
        .w_full()
        .h(TITLE_BAR)
        .pl(14.0)
        .items_center()
        .fill(rgb(0xf7f7fa))
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .window_drag()
        .modal_exempt(s.dialog.is_none())
        .child(title)
        .child(row().key("menus").ml(22.0).h_full().children(menus))
}

enum Entry {
    Action(String, &'static str, Press),
    Line,
}

fn action(label: impl Into<String>, shortcut: &'static str, press: Press) -> Entry {
    Entry::Action(label.into(), shortcut, press)
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

/// These work on one collection, so the view of all characters is left first.
pub fn leave_all(s: &mut Gallery, tx: &mut Tx) {
    if s.all {
        let open = s.open.clone();
        s.show_collection(&open, tx);
    }
}

fn entries(s: &Gallery, menu: Menu) -> Vec<Entry> {
    let hint: Press = |_, _| {};
    let guide = "CK3 game dock guide";
    match menu {
        Menu::File => vec![
            action("New character", "Ctrl+N", |s, tx| {
                leave_all(s, tx);
                s.new_character(None, None);
            }),
            action("New collection", "", |s, _| {
                s.dialog = Some(Dialog::NewCollection {
                    name: Default::default(),
                });
            }),
            action("Rename collection", "", |s, tx| {
                leave_all(s, tx);
                s.rename_collection_dialog();
            }),
            action("Delete collection", "", |s, tx| {
                leave_all(s, tx);
                s.ask_delete_collection(tx);
            }),
            Entry::Line,
            action("Import collection…", "", |s, tx| s.choose_import(tx)),
            action("Export collection…", "", |s, tx| {
                leave_all(s, tx);
                s.choose_export(tx);
            }),
            action("Open archive folder", "", |s, tx| s.open_archive_folder(tx)),
            action("Save archive", "Ctrl+S", |s, tx| s.save_now(tx)),
            Entry::Line,
            action(
                format!("Live Game Link: {}", on_off(s.dock.link_enabled())),
                "",
                |s, tx| {
                    s.toggle_live_link(tx);
                },
            ),
            Entry::Line,
            action("Exit", "Alt+F4", |_, tx| tx.request_quit()),
        ],
        Menu::Edit => vec![
            action("Undo DNA edit", "Ctrl+Z", |s, tx| s.undo_dna(false, tx)),
            action("Redo DNA edit", "Ctrl+Y", |s, tx| s.undo_dna(true, tx)),
            action("Select multiple characters", "Ctrl+Click", |s, tx| {
                s.start_picking(tx)
            }),
            action("Find a character", "Ctrl+F", |s, tx| s.search(tx)),
            action("Paste portrait from clipboard", "Ctrl+V", |s, tx| {
                s.paste_portrait(tx)
            }),
            action("Manage selected record", "", |s, _| s.manage()),
            action("Edit notes", "", |s, tx| s.edit_notes(tx)),
            action("Open DNA workbench", "", |s, _| s.open_workbench(None)),
        ],
        Menu::View => vec![
            action("Comfortable grid", "", |s, _| s.view = View::Cards),
            action("Compact grid", "", |s, _| s.view = View::Compact),
            action("Compact list", "", |s, _| s.view = View::Table),
            Entry::Line,
            action(
                format!("CK3 game dock: {}", on_off(s.dock.is_enabled())),
                "",
                |s, tx| {
                    s.toggle_dock(tx);
                },
            ),
            action("Game dock guide", "", |s, _| {
                s.dialog = Some(Dialog::DockGuide)
            }),
        ],
        Menu::Help => vec![
            action(guide, "", |s, _| s.dialog = Some(Dialog::DockGuide)),
            Entry::Line,
            action("New character", "Ctrl+N", hint),
            action("Find a character", "Ctrl+F", hint),
            action("Save archive", "Ctrl+S", hint),
            action("Duplicate character", "Ctrl+D", hint),
            action("Export collection", "Ctrl+E", hint),
            action("Paste portrait or DNA", "Ctrl+V", hint),
            action("Copy selected DNA", "Ctrl+C", hint),
            action("Undo / redo DNA", "Ctrl+Z / Ctrl+Y", hint),
            action("Manage record", "F2", hint),
            action("Add to selection", "Ctrl+Click", hint),
            action("Delete selection", "Delete", hint),
            Entry::Line,
            action("Licenses", "", |s, _| s.dialog = Some(Dialog::Licenses)),
        ],
    }
}

fn menu_line() -> El {
    divider().my(5.0)
}

fn menu_row(key: String, label: &str, press: impl Fn(&mut Gallery, &mut Tx) + 'static) -> El {
    pressable(
        row()
            .w_full()
            .h(32.0)
            .px(9.0)
            .gap(9.0)
            .items_center()
            .radius(8.0),
        key,
        label,
        press,
    )
    .role("menuitem")
    .hover_fill(rgb(0xeceaf3))
}

pub fn menu(s: &Gallery, menu: Menu) -> El {
    let button = match menu {
        Menu::File => "menu-File",
        Menu::Edit => "menu-Edit",
        Menu::View => "menu-View",
        Menu::Help => "menu-Help",
    };
    let rows = entries(s, menu)
        .into_iter()
        .enumerate()
        .map(|(index, entry)| match entry {
            Entry::Line => menu_line(),
            Entry::Action(label, shortcut, press) => {
                menu_row(format!("menu-row-{index}"), &label, move |s, tx| {
                    s.close_menu_then(tx, press)
                })
                .child(
                    text(label)
                        .font(font(BODY, 400.0))
                        .color(rgb(0x62636f))
                        .group_color(ink())
                        .grow(1.0)
                        .a11y_hidden(),
                )
                .child(
                    text(shortcut)
                        .font(font(MICRO, 400.0))
                        .color(faint())
                        .a11y_hidden(),
                )
            }
        });
    popover(242.0, 15.0)
        .role("menu")
        .focus_group()
        .focus_return(button)
        .padding(7.0)
        .anchored(button, Side::Bottom, Align::Start, -4.0)
        .children(rows)
}

type ContextRow = Option<(&'static str, &'static Icon, &'static str, bool)>;

fn context_rows(s: &Gallery, on: &ContextTarget) -> (String, Vec<ContextRow>) {
    let row = |id, icon, label| Some((id, icon, label, false));
    let danger = |id, label| Some((id, &TRASH, label, true));
    match on {
        ContextTarget::Collection(name) => (
            name.clone(),
            vec![
                row("rename", &EDIT, "Rename"),
                row("duplicate", &COPY, "Duplicate"),
                row("select", &CHECK, "Batch select"),
                None,
                danger("delete", "Delete"),
            ],
        ),
        ContextTarget::Collections => (
            format!(
                "{} collections selected",
                s.picked_collections.as_ref().map_or(0, |p| p.len())
            ),
            vec![
                danger("delete", "Delete selected"),
                None,
                row("cancel", &CLOSE, "Cancel selection"),
            ],
        ),
        ContextTarget::Characters => (
            format!(
                "{} records selected",
                s.picked.as_ref().map_or(0, |p| p.len())
            ),
            vec![
                row("transfer", &ARROW, "Move / Copy"),
                None,
                danger("delete", "Delete selected"),
            ],
        ),
        ContextTarget::Character(id) => {
            let favorite = if s.is_favorite(id) {
                "Remove favorite"
            } else {
                "Add favorite"
            };
            let compared = s.comparison.ids.contains(id);
            let compare = if compared {
                "Remove from comparison"
            } else {
                "Add to comparison"
            };
            (
                s.character(id).map(|c| c.name.clone()).unwrap_or_default(),
                vec![
                    row("manage", &EDIT, "Manage record"),
                    row("appearance", &PALETTE, "Customize appearance"),
                    row("favorite", &STAR, favorite),
                    row("compare", &COLUMNS, compare),
                    None,
                    row("copy-dna", &COPY, "Copy DNA"),
                    row("paste-dna", &DOWNLOAD, "Paste DNA"),
                    row("transfer", &ARROW, "Move / Copy"),
                    row("duplicate", &COPY, "Duplicate"),
                    None,
                    danger("delete", "Delete"),
                ],
            )
        }
    }
}

fn run_context(s: &mut Gallery, on: &ContextTarget, action: &str, tx: &mut Tx) {
    s.popup = None;
    match (on, action) {
        (ContextTarget::Collection(_), "rename") => s.rename_collection_dialog(),
        (ContextTarget::Collection(_), "duplicate") => s.duplicate_collection(tx),
        (ContextTarget::Collection(name), "select") => s.pick_collection(name, tx),
        (ContextTarget::Collection(_), _) => s.ask_delete_collection(tx),
        (ContextTarget::Collections, "cancel") => s.picked_collections = None,
        (ContextTarget::Collections, _) => s.ask_delete_collections(tx),
        (ContextTarget::Characters, "transfer") => {
            let ids = s.picked.iter().flatten().cloned().collect();
            s.ask_transfer(ids, tx);
        }
        (ContextTarget::Characters, _) => s.ask_delete(tx),
        (ContextTarget::Character(id), "favorite") => s.toggle_favorite(id, tx),
        (ContextTarget::Character(id), "compare") => s.toggle_comparison(id, tx),
        (ContextTarget::Character(id), action) => {
            s.select_quietly(id, tx);
            match action {
                "manage" => s.manage(),
                "appearance" => s.customize_appearance(),
                "copy-dna" => s.copy_dna(tx),
                "paste-dna" => s.paste_dna(tx),
                "transfer" => s.ask_transfer(vec![id.clone()], tx),
                "duplicate" => s.duplicate_character(tx),
                _ => s.ask_delete(tx),
            }
        }
    }
}

pub fn context_menu(s: &Gallery, x: f32, y: f32, on: &ContextTarget, metrics: &Metrics) -> El {
    let (heading, rows) = context_rows(s, on);
    let height: f32 = 46.0
        + rows
            .iter()
            .map(|row| if row.is_some() { 32.0 } else { 11.0 })
            .sum::<f32>();
    let rows = rows.into_iter().map(|row| {
        let Some((id, shape, label, danger)) = row else {
            return menu_line();
        };
        let color = if danger { rgb(0xb4544a) } else { rgb(0x62636f) };
        let lit = if danger { rgb(0x9c4138) } else { ink() };
        let on = on.clone();
        let button = menu_row(format!("context-{id}"), label, move |s, tx| {
            run_context(s, &on, id, tx);
        });
        let button = if danger {
            button.hover_fill(rgba(0xaa4a39, 0.12))
        } else {
            button
        };
        button
            .child(icon(shape, 14.0, color).group_color(lit))
            .child(
                text(label)
                    .font(font(CONTROL, 400.0))
                    .color(color)
                    .group_color(lit)
                    .a11y_hidden(),
            )
    });
    let heading = text(heading.to_uppercase())
        .font(spaced(CAPTION, 500.0, 0.08))
        .color(faint())
        .px(9.0)
        .pt(6.0)
        .pb(8.0)
        .truncate();
    popover(210.0, 15.0)
        .role("menu")
        .focus_group()
        .padding(6.0)
        .absolute(
            x.min(metrics.width - 218.0).max(8.0),
            y.min(metrics.height - height - 8.0).max(8.0),
        )
        .child(heading)
        .child(el())
        .children(rows)
}
