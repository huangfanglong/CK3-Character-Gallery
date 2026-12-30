//! Up to four characters beside each other, above the page and without covering the menus.

use rune::{Color, El, ScrollSpec, Side, Transition, col, el, row, text};

use super::Metrics;
use super::card::color;
use super::icons::*;
use super::portrait::{portrait, whole_portrait};
use super::quick_look::centered;
use super::theme::*;
use super::widgets::{
    divider, eyebrow, icon_button, icon_button_with, pressable, segment, segments, slim_scroll_bar,
};
use crate::gallery::{ComparisonTab, Gallery, PictureSize, Place};

pub fn tray(s: &Gallery, metrics: &Metrics) -> Option<El> {
    let places = s.compared();
    if places.is_empty() {
        return None;
    }
    let expanded = s.comparison.expanded && places.len() >= 2;
    let room = metrics.main_width() - 48.0;
    let tray = if expanded {
        let height = (metrics.height - 150.0).min(680.0);
        open_tray(s, &places, metrics).w(room.min(1060.0)).h(height)
    } else {
        bar(s, &places, metrics).w(room.min(780.0))
    };
    let tray = tray
        .key(if expanded { "compare" } else { "compare-bar" })
        .label("Character comparison")
        .on_background_press(|_: &mut Gallery| {})
        .transition(Transition::offset(0.0, 16.0).combined(Transition::opacity()));
    Some(
        row()
            .pin(Some(0.0), None, Some(0.0), Some(88.0))
            .justify_center()
            .child(tray),
    )
}

fn remove_button(s: &Gallery, place: Place, size: f32) -> El {
    let character = s.at(place);
    let id = character.id.clone();
    let label = format!("Remove {} from comparison", character.name);
    let key = format!("compare-remove-{id}");
    icon_button_with(
        key,
        icon(&CLOSE, if size < 26.0 { 12.0 } else { 16.0 }, rgb(0x92939e)).group_color(ink()),
        size,
        &label,
        move |s, tx| {
            s.remove_from_comparison(&id);
            if s.comparison.expanded {
                tx.focus("compare-collapse", false);
            }
        },
    )
    .hover_fill(rgb(0xeceaf1))
}

fn bar(s: &Gallery, places: &[Place], metrics: &Metrics) -> El {
    let label = col()
        .gap(2.0)
        .pr(11.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], line())
        .child(
            text("COMPARE")
                .font(spaced(MICRO, 650.0, 0.14))
                .color(rgb(0x8a809c)),
        )
        .child(
            text(format!("{}/4", places.len()))
                .font(font(CONTROL, 700.0))
                .color(rgb(0x666774)),
        );
    let chips = places.iter().map(|&place| {
        let character = s.at(place);
        let picture = el().size(29.0, 32.0).radius(8.0).child(portrait(
            s,
            character,
            character.cover(),
            PictureSize::Thumb,
            metrics.scale,
            8.0,
            true,
        ));
        row()
            .key(format!("compare-chip-{}", character.id))
            .min_w(96.0)
            .max_w(180.0)
            .shrink()
            .min_h(40.0)
            .pl(4.0)
            .pr(5.0)
            .py(4.0)
            .gap(7.0)
            .items_center()
            .radius(12.0)
            .fill(rgba(0xebeaf1, 0.72))
            .border(1.0, rgba(0x1c1d24, 0.07))
            .child(picture)
            .child(
                text(character.name.as_str())
                    .font(font(BODY, 620.0))
                    .color(rgb(0x555662))
                    .truncate(),
            )
            .child(remove_button(s, place, 24.0))
    });
    let enough = places.len() >= 2;
    let words = if enough { "Compare" } else { "Add one more" };
    let ink_color = if enough { Color::WHITE } else { rgb(0x9998a4) };
    let expand = pressable(
        row().min_h(40.0).px(13.0).gap(6.0).center().radius(11.0),
        "compare-expand",
        words,
        |s, tx| {
            s.comparison.expanded = true;
            tx.focus("compare-collapse", false);
        },
    )
    .disabled(!enough)
    .fill(if enough { rgb(0x292632) } else { rgb(0xe4e2ea) })
    .child(icon(&COLUMNS, 13.0, ink_color))
    .child(
        text(words)
            .font(font(BODY, 650.0))
            .color(ink_color)
            .a11y_hidden(),
    );
    let expand = if enough {
        expand.hover_fill(rgb(0x403a50))
    } else {
        expand
    };
    row()
        .min_h(62.0)
        .pl(14.0)
        .pr(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(19.0)
        .fill(rgba(0xf9f9fc, 0.88))
        .border(1.0, rgba(0xffffff, 0.92))
        .backdrop_blur(frost(30.0, 1.8))
        .box_shadow(shadow(18.0, 55.0, rgba(0x2b2643, 0.18)))
        .child(label)
        .child(
            row()
                .min_w(0.0)
                .grow(1.0)
                .shrink()
                .gap(6.0)
                .padding(2.0)
                .children(chips),
        )
        .child(expand)
        .child(
            icon_button("compare-clear", &CLOSE, 32.0, "Clear comparison", |s, _| {
                s.clear_comparison();
            })
            .hover_fill(rgb(0xebe9f0)),
        )
}

fn open_tray(s: &Gallery, places: &[Place], metrics: &Metrics) -> El {
    let tab = |tab: ComparisonTab, label: &'static str| {
        segment(
            format!("compare-tab-{label}"),
            label,
            32.0,
            s.comparison.tab == tab,
            move |s, _| {
                s.comparison.tab = tab;
            },
        )
        .px(12.0)
    };
    let tabs = segments()
        .w_fit()
        .role("tablist")
        .label("Comparison view")
        .child(tab(ComparisonTab::Portraits, "Portraits"))
        .child(tab(ComparisonTab::Dna, "DNA differences"));
    let about = col()
        .gap(3.0)
        .child(eyebrow("OPTICAL COMPARISON", rgb(0x8174d8)))
        .child(
            text(format!("{} records", places.len()))
                .font(font(CONTROL, 700.0))
                .color(rgb(0x4c4d58)),
        );
    let up = icon(&CHEVRON, 16.0, rgb(0x777886))
        .group_color(ink())
        .rotate(std::f32::consts::PI);
    let tools = row()
        .gap(4.0)
        .items_center()
        .children((s.comparison.tab == ComparisonTab::Portraits).then(|| zoom(s)))
        .child(
            icon_button_with(
                "compare-collapse",
                up,
                32.0,
                "Collapse comparison",
                |s, tx| {
                    s.comparison.expanded = false;
                    tx.focus("compare-expand", false);
                },
            )
            .hover_fill(rgb(0xe9e7ef)),
        )
        .child(
            icon_button("compare-clear", &TRASH, 32.0, "Clear comparison", |s, _| {
                s.clear_comparison();
            })
            .hover_fill(rgb(0xe9e7ef)),
        );
    let head = row()
        .w_full()
        .min_h(70.0)
        .pl(20.0)
        .pr(16.0)
        .py(12.0)
        .gap(16.0)
        .items_center()
        .fill(rgba(0xffffff, 0.36))
        .border_sides([0.0, 0.0, 1.0, 0.0], rgba(0x1c1d24, 0.07))
        .child(about)
        .child(row().grow(1.0).justify_center().child(tabs))
        .child(tools);
    let cards = places
        .iter()
        .map(|&place| record(s, place, places, metrics));
    /* A clip would cut off the shadow of its own element. */
    let content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(24.0)
        .child(head)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(1.0)
                .fill(rgba(0x1c1d24, 0.07))
                .children(cards),
        );
    col()
        .radius(24.0)
        .fill(rgba(0xf7f7fb, 0.93))
        .border(1.0, rgba(0xffffff, 0.9))
        .backdrop_blur(frost(36.0, 1.7))
        .box_shadow(shadow(28.0, 90.0, rgba(0x221d34, 0.25)))
        .child(content)
}

fn zoom(s: &Gallery) -> El {
    let zoom = s.comparison.zoom;
    let step = |key: &str, sign: &str, label: &str, steps: f32, on: bool| {
        pressable(
            row().size(26.0, 26.0).center().radius(6.0),
            key,
            label,
            move |s, _| {
                s.zoom_comparison(steps);
            },
        )
        .disabled(!on)
        .opacity(if on { 1.0 } else { 0.3 })
        .hover_fill(Color::WHITE)
        .child(
            text(sign)
                .font(font(16.0, 400.0))
                .color(rgb(0x656673))
                .a11y_hidden(),
        )
    };
    row()
        .h(32.0)
        .padding(2.0)
        .gap(4.0)
        .items_center()
        .radius(9.0)
        .fill(rgb(0xebeaf0))
        .border(1.0, rgba(0x1c1d24, 0.06))
        .label("Synchronized portrait zoom")
        .child(step(
            "compare-zoom-out",
            "−",
            "Zoom out all portraits",
            -1.0,
            zoom > 1.0,
        ))
        .child(
            text(format!("{:.0}%", zoom * 100.0))
                .font(font(MICRO, 650.0))
                .color(rgb(0x6c6d79))
                .min_w(38.0)
                .align(rune::Align::Center),
        )
        .child(step(
            "compare-zoom-in",
            "+",
            "Zoom in all portraits",
            1.0,
            zoom < 3.0,
        ))
}

fn record(s: &Gallery, place: Place, places: &[Place], metrics: &Metrics) -> El {
    let character = s.at(place);
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            text(character.name.as_str())
                .font(spaced(READING, 680.0, -0.025))
                .color(color(character.name_color, ink()))
                .truncate(),
        )
        .child(
            text(s.collections[place.collection].name.as_str())
                .font(font(BODY, 400.0))
                .color(rgb(0x92939e))
                .truncate(),
        );
    let head = row()
        .w_full()
        .min_h(62.0)
        .pl(15.0)
        .pr(12.0)
        .pt(12.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .child(names)
        .child(remove_button(s, place, 27.0));
    let body = match s.comparison.tab {
        ComparisonTab::Portraits => portraits(s, place, metrics),
        ComparisonTab::Dna => dna(s, place, places),
    };
    col()
        .key(format!("compare-{}", character.id))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(rgba(0xf9f9fc, 0.96))
        .child(head)
        .child(divider())
        .child(body)
}

fn portraits(s: &Gallery, place: Place, metrics: &Metrics) -> El {
    let character = s.at(place);
    let count = character.images.len();
    let chosen = s.comparison.variants.get(&character.id).copied();
    let viewed = chosen
        .filter(|&index| index < count)
        .unwrap_or(character.cover());
    let picture = whole_portrait(s, character, viewed, metrics.scale, true);
    let viewport = col()
        .key("compare-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(rgb(0xe1deea))
        .scroll_xy()
        .child(
            el().w_frac(s.comparison.zoom)
                .h_frac(s.comparison.zoom)
                .child(picture),
        );
    let variants = (count > 1).then(|| {
        let thumbs = (0..count).map(|index| {
            let active = index == viewed;
            let id = character.id.clone();
            let label = format!("{} variant {}", character.name, index + 1);
            let thumb = el().size(38.0, 48.0).radius(8.0);
            let key = format!("compare-variant-{index}");
            let thumb = pressable(thumb, key, label, move |s, _| {
                s.comparison.variants.insert(id.clone(), index);
            })
            .checked(active)
            .opacity(if active { 1.0 } else { 0.64 })
            .child(portrait(
                s,
                character,
                index,
                PictureSize::Thumb,
                metrics.scale,
                8.0,
                active,
            ))
            .child(
                row()
                    .pin(None, None, Some(2.0), Some(2.0))
                    .min_w(13.0)
                    .h(13.0)
                    .center()
                    .radius(4.0)
                    .fill(rgba(0x1e1c27, 0.72))
                    .child(
                        text((index + 1).to_string())
                            .font(font(MICRO, 400.0))
                            .color(Color::WHITE),
                    ),
            );
            if active {
                thumb
                    .border(1.0, accent())
                    .box_shadow(ring(2.0, rgba(0x6c5ce7, 0.2)))
            } else {
                thumb
            }
        });
        row()
            .w_full()
            .min_h(68.0)
            .px(10.0)
            .py(9.0)
            .gap(6.0)
            .justify_center()
            .scroll_x()
            .fill(rgba(0xf9f9fc, 0.98))
            .border_sides([1.0, 0.0, 0.0, 0.0], rgba(0x1c1d24, 0.06))
            .label(format!("{} portrait variants", character.name))
            .children(thumbs)
    });
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(viewport)
        .children(variants)
}

/// Which lines of the first text differ from the same line of any other.
fn differing_lines(dna: &str, others: &[&str]) -> Vec<bool> {
    let others: Vec<Vec<&str>> = others.iter().map(|dna| dna.split('\n').collect()).collect();
    dna.split('\n')
        .enumerate()
        .map(|(index, line)| {
            others
                .iter()
                .any(|other| other.get(index).map_or("", |l| l.trim()) != line.trim())
        })
        .collect()
}

fn dna(s: &Gallery, place: Place, places: &[Place]) -> El {
    let character = s.at(place);
    if character.is_draft() {
        return col()
            .grow(1.0)
            .w_full()
            .center()
            .gap(8.0)
            .child(centered("∅", 28.0))
            .child(centered("No DNA in this record.", BODY));
    }
    let others: Vec<&str> = places
        .iter()
        .filter(|&&other| other != place)
        .map(|&other| s.at(other).dna.as_str())
        .collect();
    let different = differing_lines(&character.dna, &others);
    let count = different.iter().filter(|different| **different).count();
    let words = format!("differing line{}", if count == 1 { "" } else { "s" });
    let summary = row()
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(5.0)
        .items_baseline()
        .child(
            text(count.to_string())
                .font(font(CONTROL, 700.0))
                .color(rgb(0x6654d4)),
        )
        .child(text(words).font(font(BODY, 400.0)).color(rgb(0x8a8b96)));
    let style = mono(BODY).lh(BODY * 1.65);
    let lines =
        character
            .dna
            .split('\n')
            .zip(&different)
            .enumerate()
            .map(|(index, (line, &off))| {
                let number = text(format!("{:02}", index + 1))
                    .font(style)
                    .color(if off { rgb(0x7665d5) } else { rgb(0xaaa9b3) })
                    .w(31.0)
                    .pr(7.0)
                    .align(rune::Align::End);
                let code = text(if line.is_empty() { " " } else { line })
                    .font(style)
                    .mono_tab_columns(TAB)
                    .color(if off { rgb(0x443878) } else { rgb(0x686976) })
                    .wrap_anywhere()
                    .grow(1.0)
                    .min_w(0.0)
                    .pl(8.0)
                    .pr(12.0)
                    .selectable(true);
                let row = row().w_full().min_h(25.0).pt(3.0).child(number).child(code);
                if off {
                    row.fill(rgba(0x6c5ce7, 0.1))
                        .border_sides([0.0, 0.0, 0.0, 3.0], rgb(0x8a78ed))
                        .help("This line differs between records")
                        .help_side(Side::Top)
                } else {
                    row
                }
            });
    let list = slim_scroll_bar(
        col()
            .key("compare-dna")
            .label(format!(
                "{} DNA with differences highlighted",
                character.name
            ))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .pt(8.0)
            .pb(18.0)
            .fill(rgb(0xf0eff4))
            .scroll(ScrollSpec::default())
            .children(lines),
    );
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(summary)
        .child(divider())
        .child(list)
}

#[cfg(test)]
mod tests {
    use super::differing_lines;

    #[test]
    fn lines_are_compared_without_their_indentation() {
        let different = differing_lines("a\n  b\nc\nd", &["a\nb\nx"]);
        assert_eq!(different, [false, false, true, true]);
        assert_eq!(differing_lines("a", &["a", "b"]), [true]);
    }
}
