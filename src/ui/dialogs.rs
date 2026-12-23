//! The smaller dialogs: names, confirmations, moving records and questions.

use rune::{Align, Color, El, ScrollSpec, Side, Tx, col, el, row, text};

use super::icons::*;
use super::theme::*;
use super::widgets::{
    close_button, danger_button, dialog_field, entry, eyebrow, field_label, outline_button,
    pressable, primary_button, primary_button_with, slim_scroll_bar,
};
use super::{popover, sheet};
use crate::gallery::{Dialog, Gallery};
use archive::MAX_NAME_LENGTH;

const WIDTH: f32 = 450.0;

/// The purple line, the title and the explanation every dialog starts with.
pub fn intro(kind: &str, title: &str, copy: Option<String>) -> El {
    col()
        .w_full()
        .child(eyebrow(kind, rgb(0x8174d8)))
        .child(
            text(title)
                .font(spaced(27.0, 680.0, -0.035).lh(27.0 * 1.2))
                .color(ink())
                .wrap_anywhere()
                .pr(24.0)
                .mt(12.0)
                .mb(9.0),
        )
        .children(copy.map(|copy| {
            text(copy)
                .font(font(CONTROL, 400.0).lh(19.5))
                .color(rgb(0x747582))
                .wrap()
        }))
}

pub fn corner_close() -> El {
    el().pin(None, Some(24.0), Some(24.0), None)
        .child(close_button(|s, tx| s.close_dialog(tx)))
}

fn buttons() -> El {
    row().w_full().mt(25.0).gap(8.0).justify_end().flex_wrap()
}

fn cancel() -> El {
    outline_button("dialog-cancel", "Cancel", |s, tx| s.close_dialog(tx))
}

/// A question whose answer cannot be taken back. `enter` says what that key does.
fn confirmation(
    kind: &str,
    title: String,
    copy: String,
    (yes, enter): (&str, Enter),
    confirm: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    let hint = |words: &str| text(words).font(font(CAPTION, 400.0)).color(muted());
    let (mut no, mut yes) = (cancel(), danger_button("dialog-confirm", yes, confirm));
    let enter = match enter {
        Enter::Cancels => {
            no = no.autofocus();
            None
        }
        Enter::Confirms => Some("ENTER TO CONFIRM"),
        Enter::Continues => Some("ENTER TO CONTINUE"),
    };
    if enter.is_some() {
        yes = yes.autofocus().default_button();
    }
    sheet(WIDTH, 28.0)
        .child(intro(kind, &title, Some(copy)))
        .child(buttons().child(no).child(yes))
        .child(
            row()
                .w_full()
                .mt(13.0)
                .gap(16.0)
                .justify_end()
                .children(enter.map(hint))
                .child(hint("ESC TO CANCEL")),
        )
}

enum Enter {
    Confirms,
    Continues,
    Cancels,
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

pub fn view(s: &Gallery, dialog: &Dialog) -> El {
    let name_of = |s: &Gallery| {
        s.selected_character()
            .map(|c| c.name.clone())
            .unwrap_or_default()
    };
    let cannot_undo = "This cannot be undone.";
    match dialog {
        Dialog::LiveLinkConsent => live_link(),
        Dialog::DockGuide => guide(),
        Dialog::Licenses => licenses(),
        Dialog::NewCharacter { name, portrait, dna } => {
            let (kind, copy) = match (portrait, dna) {
                (Some(_), _) => (
                    "NEW RECORD FROM CLIPBOARD",
                    "Create the record first, then position the copied portrait.",
                ),
                (None, Some(_)) => (
                    "NEW RECORD FROM DNA",
                    "Name this character to create a portrait-empty record with the copied DNA.",
                ),
                (None, None) => (
                    "NEW ARCHIVE RECORD",
                    "Start with a name. Portrait, DNA, and tags can be added from the inspector.",
                ),
            };
            sheet(WIDTH, 28.0)
                .child(corner_close())
                .child(intro(kind, "Name the character", Some(copy.into())))
                .child(
                    dialog_field(
                        "Character name",
                        name,
                        "e.g. Ragnhild of Jorvik",
                        MAX_NAME_LENGTH,
                        |s| match &mut s.dialog {
                            Some(Dialog::NewCharacter { name, .. }) => Some(name),
                            _ => None,
                        },
                        |s, tx| s.create_character(tx),
                    )
                    .mt(23.0),
                )
                .child(buttons().child(cancel()).child(primary_button_with(
                    "dialog-confirm",
                    "Create record",
                    &ARROW,
                    |s, tx| s.create_character(tx),
                )))
        }
        Dialog::NewCollection { name } => sheet(WIDTH, 28.0)
            .child(corner_close())
            .child(intro("NEW COLLECTION", "Add a new collection", None))
            .child(
                dialog_field(
                    "Collection name",
                    name,
                    "e.g. The Baltic Court",
                    MAX_NAME_LENGTH,
                    |s| match &mut s.dialog {
                        Some(Dialog::NewCollection { name }) => Some(name),
                        _ => None,
                    },
                    |s, tx| s.create_collection(tx),
                )
                .mt(8.0),
            )
            .child(buttons().child(cancel()).child(primary_button_with(
                "dialog-confirm",
                "Create collection",
                &ARROW,
                |s, tx| s.create_collection(tx),
            ))),
        Dialog::RenameCollection { name } => sheet(WIDTH, 28.0)
            .child(corner_close())
            .child(intro("RENAME COLLECTION", &format!("Rename {}", s.open), None))
            .child(
                dialog_field(
                    "Collection name",
                    name,
                    "",
                    MAX_NAME_LENGTH,
                    |s| match &mut s.dialog {
                        Some(Dialog::RenameCollection { name }) => Some(name),
                        _ => None,
                    },
                    |s, tx| s.confirm_rename_collection(tx),
                )
                .mt(8.0),
            )
            .child(buttons().child(cancel()).child(primary_button_with(
                "dialog-confirm",
                "Save name",
                &CHECK,
                |s, tx| s.confirm_rename_collection(tx),
            ))),
        Dialog::Import { name, busy, .. } => sheet(WIDTH, 28.0)
            .child(corner_close())
            .child(intro(
                "IMPORT COLLECTION",
                "Bring in a court",
                Some("Portraits, DNA, notes, and collection metadata will be copied into this archive. The original folder stays untouched.".into()),
            ))
            .child(
                dialog_field(
                    "Collection name",
                    name,
                    "e.g. House of Wessex",
                    MAX_NAME_LENGTH,
                    |s| match &mut s.dialog {
                        Some(Dialog::Import { name, .. }) => Some(name),
                        _ => None,
                    },
                    |s, tx| s.import(tx),
                )
                .mt(23.0),
            )
            .child(buttons().child(cancel()).child(
                primary_button_with(
                    "dialog-confirm",
                    if *busy { "Importing collection" } else { "Import collection" },
                    &ARROW,
                    |s, tx| s.import(tx),
                )
                .disabled(*busy)
                .opacity(if *busy { 0.42 } else { 1.0 }),
            )),
        Dialog::ReplaceExport { folder } => {
            let name = folder.file_name().map(|name| name.to_string_lossy().into_owned());
            let folder = folder.clone();
            confirmation(
                "EXPORT COLLECTION",
                format!("Replace the existing export \"{}\"?", name.unwrap_or_default()),
                "The existing folder is kept until the new export is complete.".into(),
                ("Replace export", Enter::Cancels),
                move |s, _| s.export(folder.clone(), true),
            )
        }
        Dialog::DeleteCollection => {
            let count = s.collection().map_or(0, |c| c.characters.len());
            confirmation(
                "DELETE COLLECTION",
                format!("Remove {}?", s.open),
                format!("This removes the collection and its {count} character record{}. {cannot_undo}", plural(count)),
                ("Delete collection", Enter::Confirms),
                |s, tx| {
                    let open = s.open.clone();
                    s.delete_collections(vec![open], tx);
                },
            )
        }
        Dialog::DeleteCollections => {
            let picked: Vec<String> = s.picked_collections.iter().flatten().cloned().collect();
            let chosen = s.collections.iter().filter(|c| picked.contains(&c.name));
            let count: usize = chosen.map(|c| c.characters.len()).sum();
            confirmation(
                "DELETE COLLECTIONS",
                format!("Remove {} collection{}?", picked.len(), plural(picked.len())),
                format!("This removes {count} character record{} from the selected collections. {cannot_undo}", plural(count)),
                ("Delete selected", Enter::Confirms),
                move |s, tx| s.delete_collections(picked.clone(), tx),
            )
        }
        Dialog::DeleteCharacter => confirmation(
            "DELETE CHARACTER",
            format!("Remove {}?", name_of(s)),
            "This removes the character record from the collection. Portrait files associated with it will no longer appear in the archive.".into(),
            ("Delete character", Enter::Confirms),
            |s, tx| {
                let ids = s.selected.iter().cloned().collect();
                s.delete_characters(ids, tx);
            },
        ),
        Dialog::DeleteCharacters => {
            let count = s.picked.as_ref().map_or(0, |picked| picked.len());
            confirmation(
                "DELETE CHARACTERS",
                format!("Remove {count} character{}?", plural(count)),
                format!("This removes the selected records from {}. {cannot_undo}", s.open),
                ("Delete selected", Enter::Confirms),
                |s, tx| {
                    let ids = s.picked.iter().flatten().cloned().collect();
                    s.delete_characters(ids, tx);
                },
            )
        }
        Dialog::DeletePortrait => confirmation(
            "DELETE PORTRAIT VARIANT",
            format!("Remove portrait {}?", s.variant.map_or(0, |variant| variant + 1)),
            format!("This permanently removes the selected portrait from {}. The character record and its other variants will remain.", name_of(s)),
            ("Delete portrait", Enter::Confirms),
            |s, tx| s.delete_portrait(tx),
        ),
        Dialog::ReplaceDna { dna } => {
            let dna = dna.clone();
            confirmation(
                "REPLACE DNA",
                format!("Replace {}'s DNA?", name_of(s)),
                "This opens the clipboard DNA in the workbench. The current DNA is not replaced until you choose Save DNA.".into(),
                ("Replace in workbench", Enter::Continues),
                move |s, _| s.open_workbench(Some(dna.clone())),
            )
        }
        Dialog::Manage { character, name } => manage(s, character, name),
        Dialog::Transfer { ids, to, choosing } => transfer(s, ids, to, *choosing),
        _ => el(),
    }
}

fn manage(s: &Gallery, character: &str, name: &rune::TextEdit) -> El {
    let title = s
        .character(character)
        .map(|c| c.name.clone())
        .unwrap_or_default();
    let locked = s.is_sample();
    let lock = |element: El| {
        element
            .disabled(locked)
            .opacity(if locked { 0.42 } else { 1.0 })
    };
    let delete = "Delete record";
    sheet(WIDTH, 28.0)
        .child(corner_close())
        .child(intro("MANAGE RECORD", &title, None))
        .child(
            dialog_field(
                "Character name",
                name,
                "",
                MAX_NAME_LENGTH,
                |s| match &mut s.dialog {
                    Some(Dialog::Manage { name, .. }) => Some(name),
                    _ => None,
                },
                |s, tx| s.confirm_manage(tx),
            )
            .mt(8.0),
        )
        .child(
            entry(
                "customize-appearance",
                &PALETTE,
                "Customize appearance",
                "Name, title, and glow colors",
                |s, _| s.customize_appearance(),
            )
            .mt(18.0),
        )
        .child(
            lock(entry(
                "capture-live-portrait",
                &GRID,
                "Capture live portrait",
                "Record an animated CK3 window portrait",
                |s, tx| s.open_capture(tx),
            ))
            .mt(10.0),
        )
        .child(
            row()
                .w_full()
                .mt(25.0)
                .gap(8.0)
                .items_center()
                .child(
                    pressable(row().py(7.0), "delete-record", delete, |s, tx| {
                        s.ask_delete(tx)
                    })
                    .child(
                        text(delete)
                            .font(font(READING, 400.0))
                            .color(rgb(0xa34f46))
                            .group_color(rgb(0x803b35))
                            .a11y_hidden(),
                    ),
                )
                .child(el().grow(1.0))
                .child(lock(outline_button("transfer", "Move / Copy", |s, tx| {
                    let ids = s.selected.iter().cloned().collect();
                    s.ask_transfer(ids, tx);
                })))
                .child(lock(outline_button("duplicate", "Duplicate", |s, tx| {
                    s.duplicate_character(tx);
                })))
                .child(primary_button_with(
                    "dialog-confirm",
                    "Save name",
                    &CHECK,
                    |s, tx| {
                        s.confirm_manage(tx);
                    },
                )),
        )
}

fn transfer(s: &Gallery, ids: &[String], to: &str, choosing: bool) -> El {
    let one = match ids {
        [id] => s.character(id).map(|c| c.name.clone()),
        _ => None,
    };
    let several = one.is_none();
    let subject = one.unwrap_or_else(|| format!("{} selected records", ids.len()));
    let (noun, them) = if several {
        ("these records", "them")
    } else {
        ("this record", "it")
    };
    let from = &s.open;
    let copy = format!(
        "Copy keeps {noun} in {from} and duplicates {them} in the destination. Move deletes {noun} from {from} and re-creates {them} in the destination."
    );
    let field = pressable(
        row()
            .w_full()
            .h(43.0)
            .px(11.0)
            .gap(8.0)
            .items_center()
            .radius(11.0),
        "transfer-target",
        format!("Destination collection: {to}"),
        |s, tx| {
            if let Some(Dialog::Transfer { choosing, to, .. }) = &mut s.dialog {
                *choosing = !*choosing;
                if *choosing {
                    tx.focus(format!("transfer-{to}"), false);
                }
            }
        },
    )
    .expanded(choosing)
    .autofocus()
    .fill(Color::WHITE)
    .border(1.0, line_bright())
    .child(
        text(to)
            .font(font(READING, 400.0))
            .color(ink())
            .truncate()
            .grow(1.0)
            .a11y_hidden(),
    )
    .child(icon(&CHEVRON, 14.0, muted()));
    let list = choosing.then(|| {
        let others = s
            .collections
            .iter()
            .filter(|c| c.name != *from)
            .map(|collection| {
                let (name, chosen) = (collection.name.clone(), collection.name == to);
                let key = format!("transfer-{name}");
                let row = row().w_full().h(36.0).px(9.0).items_center().radius(9.0);
                let label = text(name.as_str())
                    .font(font(CONTROL, 400.0))
                    .color(if chosen { accent() } else { rgb(0x62636f) })
                    .group_color(if chosen { accent() } else { ink() })
                    .truncate()
                    .grow(1.0)
                    .a11y_hidden();
                pressable(row, key, name.clone(), move |s, tx| {
                    if let Some(Dialog::Transfer { to, choosing, .. }) = &mut s.dialog {
                        *to = name.clone();
                        *choosing = false;
                    }
                    tx.focus("transfer-target", false);
                })
                .role("option")
                .checked(chosen)
                .hover_fill(rgb(0xeeecf5))
                .child(label)
                .children(chosen.then(|| icon(&CHECK, 13.0, accent())))
            });
        popover(WIDTH - 56.0, 14.0)
            .role("listbox")
            .focus_group()
            .padding(6.0)
            .max_h(260.0)
            .scroll(ScrollSpec::default())
            .anchored("transfer-target", Side::Bottom, Align::Start, 6.0)
            .children(others)
    });
    let kind = if several {
        "MOVE OR COPY RECORDS"
    } else {
        "MOVE OR COPY RECORD"
    };
    sheet(WIDTH, 28.0)
        .child(corner_close())
        .child(intro(kind, &subject, Some(copy)))
        .child(
            col()
                .w_full()
                .mt(23.0)
                .gap(8.0)
                .child(field_label("Destination collection"))
                .child(field),
        )
        .children(list)
        .child(
            buttons()
                .child(cancel())
                .child(outline_button(
                    "copy-records",
                    "Copy to collection",
                    |s, tx| {
                        s.transfer(true, tx);
                    },
                ))
                .child(primary_button_with(
                    "dialog-confirm",
                    "Move to collection",
                    &ARROW,
                    |s, tx| s.transfer(false, tx),
                )),
        )
}

fn live_link() -> El {
    let chip = |words: &str, dark: bool| {
        row()
            .min_w(38.0)
            .h(38.0)
            .px(9.0)
            .center()
            .radius(12.0)
            .fill(if dark { rgb(0x24242e) } else { rgb(0xeeebfb) })
            .border(1.0, rgba(0x6c5ce7, 0.16))
            .child(text(words).font(font(CONTROL, 750.0)).color(if dark {
                Color::WHITE
            } else {
                rgb(0x6253c3)
            }))
    };
    let wire = el().size(46.0, 1.0).linear_gradient(
        std::f32::consts::FRAC_PI_2,
        [
            (0.0, rgb(0xbcb5e7)),
            (0.5, rgb(0x6c5ce7)),
            (1.0, rgb(0xbcb5e7)),
        ],
    );
    let small = |words: &str| {
        text(words)
            .font(font(BODY, 400.0).lh(BODY * 1.6))
            .color(rgb(0x747582))
            .wrap()
    };
    let permission = |title: &str, words: &str| {
        col()
            .w_full()
            .pl(13.0)
            .gap(4.0)
            .border_sides([0.0, 0.0, 0.0, 2.0], rgb(0xc5bde9))
            .child(text(title).font(font(CONTROL, 680.0)).color(ink()))
            .child(small(words))
    };
    sheet(540.0, 34.0)
        .child(
            row()
                .gap(10.0)
                .mb(24.0)
                .items_center()
                .child(chip("B", true))
                .child(wire)
                .child(chip("CK3", false)),
        )
        .child(intro(
            "OPTIONAL · LIVE GAME LINK",
            "Allow the app to link with your game?",
            Some("Create a portrait or apply DNA straight from the game window using the in-game dock overlay, without having to switch tabs.".into()),
        ))
        .child(
            col()
                .w_full()
                .my(20.0)
                .gap(10.0)
                .child(permission(
                    "Reads CK3 while the game is in front",
                    "About once a second, the app reads the game’s memory to see which character window is open. Import copies that character’s DNA.",
                ))
                .child(permission(
                    "Writes only when you choose Apply or Undo",
                    "Apply changes the DNA of the character open in the game. Undo puts the previous DNA back.",
                )),
        )
        .child(small("Game updates or modded gene catalogs may be incompatible."))
        .child(
            buttons()
                .child(outline_button("live-link-decline", "Keep off", |s, tx| {
                    s.answer_live_link(false, tx);
                }))
                .child(
                    primary_button_with(
                        "live-link-accept",
                        "Enable Live Game Link",
                        &ARROW,
                        |s, tx| s.answer_live_link(true, tx),
                    )
                    .autofocus(),
                ),
        )
        .child(
            small("You can toggle this feature ON/OFF in File → Live Game Link.")
                .mt(15.0)
                .align(Align::End),
        )
}

/// The licenses of the program and of the software and fonts in it, which ask to be shipped with
/// it.
fn licenses() -> El {
    const TEXT: &str = include_str!("../../assets/LICENSES.txt");
    let words = text(TEXT)
        .font(mono(CAPTION).lh(CAPTION * 1.5))
        .color(rgb(0x62636f))
        .wrap()
        .selectable(true);
    let page = col()
        .key("licenses")
        .w_full()
        .padding(14.0)
        .scroll(ScrollSpec::default())
        .child(words);
    let page = slim_scroll_bar(page)
        .h(400.0)
        .mt(14.0)
        .radius(13.0)
        .clip_rounded(13.0)
        .fill(Color::WHITE)
        .border(1.0, line_bright());
    sheet(700.0, 28.0)
        .child(corner_close())
        .child(intro("LICENSES", "This program and what it contains", None))
        .child(page)
        .child(buttons().child(
            primary_button("dialog-confirm", "Close", |s, tx| s.close_dialog(tx)).autofocus(),
        ))
}

fn guide() -> El {
    sheet(520.0, 28.0)
        .child(corner_close())
        .child(intro(
            "CK3 GAME DOCK",
            "Add a character without leaving CK3",
            None,
        ))
        .child(col().w_full().gap(9.0).children(crate::dock::guide()))
        .child(buttons().child(
            primary_button("dialog-confirm", "Got it", |s, tx| s.close_dialog(tx)).autofocus(),
        ))
}
