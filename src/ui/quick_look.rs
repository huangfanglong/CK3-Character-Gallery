//! The sheet at the right with everything about one character.

use rune::{
    Align, Anim, Color, Curve, Easing, El, PointerButton, PointerEvent, ScrollSpec, Transition, Tx,
    col, el, rich, row, text, text_input,
};

use super::card::{color, title_look};
use super::icons::*;
use super::portrait::portrait;
use super::theme::*;
use super::widgets::{
    Press, divider, eyebrow, icon_button, icon_button_with, outline_button, pressable, segment,
    segments, slim_scroll_bar, tag,
};
use super::{Metrics, TITLE_BAR, wave};
use crate::gallery::{Focus, Gallery, PictureSize, QuickTab, Rename};
use crate::windows::format_date;
use archive::Character;

const WIDTH: f32 = 450.0;
const INNER: f32 = WIDTH - 44.0;

pub fn view(
    s: &Gallery,
    character: &Character,
    metrics: &Metrics,
    press: impl Fn(&mut Gallery, PointerButton, PointerEvent, &mut Tx) + 'static,
) -> El {
    let sheet = col()
        .key("quick-look")
        .role("dialog")
        .label(format!("Quick Look: {}", character.name))
        .w(WIDTH)
        .h_full()
        .radius(24.0)
        .clip_rounded(24.0)
        .fill(rgba(0xf9f9fc, 0.93))
        .backdrop_blur(frost(32.0, 1.6))
        .border(1.0, rgba(0xffffff, 0.86))
        .transition(Transition::offset(24.0, 0.0).combined(Transition::opacity()))
        .transition_motion(
            Curve::tween(0.28, Easing::ENTER),
            Curve::tween(0.16, Easing::EASE_OUT),
        )
        .child(slim_scroll_bar(
            col()
                .key("quick-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pt(20.0)
                .px(22.0)
                .pb(18.0)
                .scroll(ScrollSpec::default())
                .child(head(s, character))
                .child(picture(s, character, metrics))
                .child(names(s, character))
                .child(tags(character))
                .child(tabs(s))
                .child(match s.quick_tab {
                    QuickTab::Overview => overview(s, character, metrics),
                    QuickTab::Dna => dna(character),
                    QuickTab::Notes => notes(character),
                }),
        ))
        .child(footer());
    let sheet = match s.wave {
        Some(started) => sheet.shader(wave::effect(started)),
        None => sheet,
    };
    let shadowed = col()
        .h_full()
        .radius(24.0)
        .box_shadow(shadow(20.0, 70.0, rgba(0x221d34, 0.22)))
        .child(sheet);
    row()
        .key("quick-overlay")
        .pin(Some(0.0), Some(TITLE_BAR), Some(0.0), Some(0.0))
        .padding(16.0)
        .justify_end()
        .fill(rgba(0x221f2d, 0.2))
        .backdrop_blur(frost(10.0, 0.9))
        .transition(Transition::opacity())
        .on_background_press(|s: &mut Gallery, tx: &mut Tx| s.close_quick_look(tx))
        .child(
            shadowed
                .on_any_press(press)
                .modal_tx(true, |s: &mut Gallery, tx| s.close_quick_look(tx)),
        )
}

fn head(s: &Gallery, character: &Character) -> El {
    let ids = s.visible_ids();
    let index = ids.iter().position(|id| *id == character.id);
    let position = index.map_or("—".to_owned(), |index| (index + 1).to_string());
    let short: String = character
        .id
        .chars()
        .take(8)
        .collect::<String>()
        .to_uppercase();
    let small = spaced(MICRO, 500.0, 0.1);
    let about = col()
        .grow(1.0)
        .gap(3.0)
        .child(eyebrow("QUICK LOOK", rgb(0x888996)))
        .child(
            text(format!("{position} / {}   {short}", ids.len()))
                .font(small)
                .color(faint()),
        );
    let step = |key: &str, label: &str, forward: bool, on: bool| {
        let quarter = std::f32::consts::FRAC_PI_2;
        let turned = icon(&CHEVRON, 16.0, rgb(0x757682))
            .group_color(ink())
            .rotate(if forward { -quarter } else { quarter });
        icon_button_with(key, turned, 30.0, label, move |s, tx| {
            s.step_quick_look(forward, tx)
        })
        .disabled(!on)
        .opacity(if on { 1.0 } else { 0.28 })
    };
    let before = index.is_some_and(|index| index > 0);
    let after = index.is_some_and(|index| index + 1 < ids.len());
    let favorite = s.is_favorite(&character.id);
    let id = character.id.clone();
    let gold = if favorite {
        rgb(0xb8860b)
    } else {
        rgb(0x757682)
    };
    let mark = star(favorite, 16.0, gold);
    row()
        .w_full()
        .gap(2.0)
        .items_center()
        .child(about)
        .child(step(
            "previous-character",
            "Previous character",
            false,
            before,
        ))
        .child(step("next-character", "Next character", true, after))
        .child(
            icon_button_with("quick-favorite", mark, 30.0, "Favorite", move |s, tx| {
                s.toggle_favorite(&id, tx);
            })
            .checked(favorite),
        )
        .child(
            icon_button(
                "close-quick-look",
                &CLOSE,
                30.0,
                "Close Quick Look",
                |s, tx| {
                    s.close_quick_look(tx);
                },
            )
            .autofocus(),
        )
}

fn picture(s: &Gallery, character: &Character, metrics: &Metrics) -> El {
    let variant = s.viewed_variant(character);
    let frame = el().w_full().h(INNER / 0.79).my(18.0).radius(18.0);
    let from = if s.stepped_forward { 30.0 } else { -30.0 };
    let image = el()
        .key(format!("quick-{}-{variant}", character.id))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(Transition::offset(from, 0.0).combined(Transition::opacity()))
        .transition_motion(Anim::from(SETTLE), Anim::from(QUICK))
        .child(portrait(
            s,
            character,
            variant,
            PictureSize::Large,
            metrics.scale,
            0.0,
            true,
        ));
    /* A clip would cut off the shadow of its own element. */
    let pictures = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_rounded(17.0)
        .child(image);
    pressable(frame, "quick-portrait", "Add portrait variant", |s, tx| {
        s.choose_portrait(tx)
    })
    .fill(rgb(0xdddde5))
    .border(1.0, rgba(0xffffff, 0.65))
    .hover_border(accent())
    .box_shadow(shadow(12.0, 30.0, rgba(0x282341, 0.1)))
    .child(pictures)
}

fn names(s: &Gallery, character: &Character) -> El {
    let style = spaced(27.0, 680.0, -0.045).lh(27.0 * 1.1);
    let name_color = color(character.name_color, ink());
    let name = match &s.rename {
        Some(Rename::Character { id, edit }) if *id == character.id => text_input(edit, style)
            .key("rename-character")
            .label("Character name")
            .single_line()
            .w_full()
            .no_focus_ring()
            .color(name_color)
            .selection_color(selected_text())
            .caret_color(accent())
            .on_edit_opt(|s: &mut Gallery| match &mut s.rename {
                Some(Rename::Character { edit, .. }) => Some(edit),
                _ => None,
            })
            .on_submit(|s: &mut Gallery, tx| s.finish_rename(tx))
            .on_focus_change(|s: &mut Gallery, focused, tx| {
                if !focused {
                    s.finish_rename(tx);
                }
            }),
        _ => {
            let label = format!("Rename {}", character.name);
            let button = row().max_w_full().self_start().gap(8.0).items_center();
            pressable(button, "quick-name", label, |s, tx| {
                s.start_rename_character(tx)
            })
            .cursor(rune::Cursor::Text)
            .child(
                text(character.name.as_str())
                    .font(style)
                    .color(name_color)
                    .wrap_anywhere()
                    .shrink(),
            )
            .child(icon(&EDIT, 27.0 * 0.42, accent()).group_opacity(0.0, 1.0))
        }
    };
    let title = text_input(&s.title.edit, font(READING, 500.0))
        .key("quick-title")
        .label("Character title")
        .single_line()
        .w_full()
        .mt(9.0)
        .no_focus_ring()
        .placeholder("Uncatalogued character", faint())
        .read_only(s.is_sample())
        .on_edit(|s: &mut Gallery| &mut s.title.edit)
        .on_submit(|_: &mut Gallery, tx| tx.blur())
        .on_focus_change(|s: &mut Gallery, focused, tx| {
            if !focused {
                s.commit_title(tx);
            }
        });
    let label = format!("Manage {}", character.name);
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(col().grow(1.0).min_w(0.0).child(name).child(title_look(
            title,
            character,
            rgb(0x8b8c97),
        )))
        .child(icon_button("quick-more", &MORE, 28.0, &label, |s, _| {
            s.manage()
        }))
}

fn tags(character: &Character) -> El {
    let chips = &character.tags;
    row()
        .w_full()
        .min_h(28.0)
        .pt(12.0)
        .gap(6.0)
        .flex_wrap()
        .children(chips.iter().map(|name| tag(name).px(8.0).py(5.0)))
}

fn tabs(s: &Gallery) -> El {
    let tab = |tab: QuickTab, label: &'static str| {
        segment(
            format!("quick-tab-{label}"),
            label,
            36.0,
            s.quick_tab == tab,
            move |s, _| {
                s.quick_tab = tab;
            },
        )
        .grow(1.0)
    };
    segments()
        .role("tablist")
        .label("Character details")
        .mt(18.0)
        .child(tab(QuickTab::Overview, "Overview"))
        .child(tab(QuickTab::Dna, "DNA"))
        .child(tab(QuickTab::Notes, "Notes"))
}

fn section_label(label: &str) -> El {
    text(label)
        .font(spaced(CAPTION, 650.0, 0.13))
        .color(muted())
}

fn overview(s: &Gallery, character: &Character, metrics: &Metrics) -> El {
    let add = "Add variant";
    let heading = row()
        .w_full()
        .min_h(30.0)
        .items_center()
        .justify_between()
        .child(section_label("PORTRAIT VARIANTS"))
        .child(
            pressable(
                row().min_h(30.0).gap(4.0).items_center(),
                "add-variant",
                add,
                |s, tx| {
                    s.choose_portrait(tx);
                },
            )
            .child(icon(&PLUS, 12.0, accent()))
            .child(
                text(add)
                    .font(font(BODY, 400.0))
                    .color(accent())
                    .a11y_hidden(),
            ),
        );
    let count = character.images.len();
    let thumbs = if count == 0 {
        text("NO PORTRAIT VARIANTS YET")
            .font(font(CAPTION, 400.0))
            .color(muted())
            .py(8.0)
    } else {
        row()
            .w_full()
            .scroll_x()
            .gap(7.0)
            .pt(10.0)
            .pb(4.0)
            .px(3.0)
            .children((0..count).map(|index| thumb(s, character, index, metrics)))
    };
    let fact = |label: &str, value: String| {
        col()
            .min_w(0.0)
            .gap(4.0)
            .child(text(label).font(spaced(MICRO, 650.0, 0.06)).color(faint()))
            .child(
                text(value)
                    .font(font(CONTROL, 400.0))
                    .color(rgb(0x555662))
                    .truncate(),
            )
    };
    let facts = el()
        .w_full()
        .equal_columns(2)
        .gaps(12.0, 20.0)
        .mt(18.0)
        .pt(16.0)
        .pb(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(fact("COLLECTION", s.open.clone()))
        .child(fact("CREATED", format_date(character.created)))
        .child(fact("MODIFIED", format_date(character.modified)))
        .child(fact("PORTRAITS", count.to_string()));
    col()
        .w_full()
        .mt(16.0)
        .child(divider().mb(10.0))
        .child(heading)
        .child(thumbs)
        .child(facts)
}

fn thumb(s: &Gallery, character: &Character, index: usize, metrics: &Metrics) -> El {
    let selected = s.focus == Focus::Portrait && s.variant == Some(index);
    let key = format!("variant-{index}");
    let playing = s.hovered.as_deref() == Some(key.as_str());
    let hover = key.clone();
    let label = format!("Select portrait variant {}", index + 1);
    let frame = el().size(45.0, 55.0).radius(9.0);
    let element = pressable(frame, key, label, move |s, _| s.choose_variant(index))
        .on_hover_change(move |s: &mut Gallery, inside, _| {
            s.hovered = inside.then(|| hover.clone());
        })
        .offset(0.0, if selected { -2.0 } else { 0.0 })
        .child(portrait(
            s,
            character,
            index,
            PictureSize::Thumb,
            metrics.scale,
            9.0,
            playing,
        ))
        .child(
            text(format!("{:02}", index + 1))
                .font(font(MICRO, 400.0))
                .color(Color::WHITE)
                .text_shadow(0.0, 1.0, 3.0, rgb(0))
                .pin(None, None, Some(3.0), Some(2.0))
                .a11y_hidden(),
        );
    if selected {
        element
            .border(1.0, accent())
            .box_shadow(ring(2.0, rgba(0x6c5ce7, 0.2)))
    } else {
        element
            .border(1.0, rgba(0x1c1d24, 0.12))
            .hover_border(rgb(0x9a8deb))
    }
}

fn dna(character: &Character) -> El {
    let length = character.dna.encode_utf16().count();
    let heading = row()
        .w_full()
        .min_h(30.0)
        .items_center()
        .justify_between()
        .child(section_label("DNA SEQUENCE"))
        .child(section_label(&format!("{length} CHARACTERS")));
    let content = if character.dna.is_empty() {
        col()
            .w_full()
            .items_center()
            .gap(12.0)
            .px(12.0)
            .py(25.0)
            .child(
                text("No DNA has been added to this record.")
                    .font(font(BODY, 400.0))
                    .color(muted()),
            )
            .child(outline_button(
                "open-workbench",
                "Open DNA workbench",
                |s, _| {
                    s.open_workbench(None);
                },
            ))
    } else {
        slim_scroll_bar(
            col()
                .key("quick-dna")
                .w_full()
                .max_h(210.0)
                .mt(8.0)
                .padding(13.0)
                .radius(12.0)
                .fill(rgb(0xefeff4))
                .border(1.0, line())
                .scroll(ScrollSpec::default())
                .child(
                    text(character.dna.as_str())
                        .font(mono(BODY).lh(BODY * 1.65))
                        .mono_tab_columns(TAB)
                        .color(rgb(0x55515f))
                        .wrap_anywhere()
                        .selectable(true),
                ),
        )
    };
    col()
        .w_full()
        .mt(18.0)
        .child(divider().mb(12.0))
        .child(heading)
        .child(content)
}

fn notes(character: &Character) -> El {
    let heading = row()
        .w_full()
        .min_h(30.0)
        .items_center()
        .justify_between()
        .child(section_label("NOTES & TAGS"))
        .child(icon_button(
            "edit-note",
            &EDIT,
            30.0,
            "Edit notes",
            |s, tx| s.edit_notes(tx),
        ));
    let note = if character.note.is_empty() {
        "Add notes or #tags."
    } else {
        character.note.as_str()
    };
    let words = rich(note, super::editors::tag_spans(note))
        .font(font(BODY, 400.0).lh(BODY * 1.7))
        .color(rgb(0x686976));
    let field = pressable(
        el().w_full().min_h(120.0).mt(7.0).padding(8.0).radius(10.0),
        "note",
        "Edit notes",
        |s, tx| s.edit_notes(tx),
    )
    .hover_fill(Color::WHITE)
    .child(words.w_full());
    col()
        .w_full()
        .mt(18.0)
        .child(divider().mb(12.0))
        .child(heading)
        .child(field)
}

fn footer() -> El {
    let light = |key: &str, label: &str, press: Press| {
        pressable(
            row().grow(1.0).h(36.0).gap(7.0).center().radius(11.0),
            key,
            label,
            press,
        )
        .border(1.0, line_bright())
        .hover_border(rgb(0xc8c4d4))
        .hover_fill(Color::WHITE)
    };
    let words = |label: &str, color: Color, lit: Color| {
        let weight = if color == Color::WHITE { 700.0 } else { 400.0 };
        text(label)
            .font(font(BODY, weight))
            .color(color)
            .group_color(lit)
            .a11y_hidden()
    };
    let gray = rgb(0x62636f);
    let copy = light("copy-dna", "Copy DNA", |s, tx| s.copy_dna(tx))
        .child(icon(&COPY, 16.0, gray).group_color(ink()))
        .child(words("Copy DNA", gray, ink()));
    let manage = light("manage", "Manage", |s, _| s.manage()).child(words("Manage", gray, ink()));
    let workbench = pressable(
        row().grow(1.15).h(36.0).gap(7.0).center().radius(11.0),
        "workbench",
        "Workbench",
        |s, _| s.open_workbench(None),
    )
    .fill(dark_button())
    .hover_fill(rgb(0x373243))
    .child(words("Workbench", Color::WHITE, Color::WHITE))
    .child(icon(&ARROW, 16.0, Color::WHITE));
    row()
        .w_full()
        .gap(6.0)
        .pt(13.0)
        .px(18.0)
        .pb(16.0)
        .fill(rgba(0xf9f9fc, 0.94))
        .border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(copy)
        .child(manage)
        .child(workbench)
}

/// Text in the middle of an empty place.
pub fn centered(words: &str, size: f32) -> El {
    text(words)
        .font(font(size, 400.0))
        .color(rgb(0x92939e))
        .align(Align::Center)
}
