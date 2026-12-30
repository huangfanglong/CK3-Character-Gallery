//! Choosing the colors of a character's name and title.

use rune::{Color, El, Key, KeyEvent, Phase as DragPhase, col, el, row, text, text_input};

use super::card::color;
use super::dialogs::{corner_close, intro};
use super::icons::CHECK;
use super::theme::*;
use super::widgets::{outline_button, pressable, primary_button_with};
use super::{Metrics, tall_sheet};
use crate::gallery::{Appearance, ColorField, Dialog, Gallery, PRESETS, from_hsv};

fn change(s: &mut Gallery, change: impl FnOnce(&mut Appearance)) {
    if let Some(Dialog::Appearance(edited)) = &mut s.dialog {
        change(edited);
    }
}

pub fn view(s: &Gallery, edited: &Appearance, metrics: &Metrics) -> El {
    let Some(character) = s.character(&edited.character) else {
        return el();
    };
    let title = if character.title.is_empty() {
        "Character title"
    } else {
        &character.title
    };
    let title = text(title)
        .font(font(CONTROL, 400.0))
        .color(color(edited.color(ColorField::Title), rgb(0xc8cec5)))
        .wrap();
    let title = match edited.color(ColorField::Glow) {
        Some(glow) => {
            let glow = color(Some(glow), Color::WHITE);
            title
                .text_shadow(0.0, 0.0, 4.0, glow)
                .text_shadow(0.0, 0.0, 11.0, glow)
        }
        None => title,
    };
    let preview = col()
        .w_full()
        .mt(20.0)
        .px(16.0)
        .py(18.0)
        .gap(6.0)
        .radius(14.0)
        .fill(rgb(0x22212c))
        .label("Appearance preview")
        .child(
            text(character.name.as_str())
                .font(font(22.0, 600.0))
                .color(color(edited.color(ColorField::Name), rgb(0xebe7dc)))
                .wrap(),
        )
        .child(title);
    let title = intro(
        "RECORD APPEARANCE",
        &format!("Customize {}", character.name),
        None,
    );
    let fields = col()
        .w_full()
        .mt(22.0)
        .children(ColorField::ALL.map(|f| field(edited, f)));
    let foot = row()
        .w_full()
        .mt(9.0)
        .gap(8.0)
        .child(outline_button("reset-appearance", "Reset all", |s, _| {
            change(s, Appearance::reset);
        }))
        .child(el().grow(1.0))
        .child(outline_button("dialog-cancel", "Cancel", |s, tx| {
            s.close_dialog(tx)
        }))
        .child(primary_button_with(
            "dialog-confirm",
            "Save appearance",
            &CHECK,
            |s, tx| s.save_appearance(tx),
        ));
    let head = [corner_close(), title];
    tall_sheet(660.0, 28.0, metrics, head, [preview, fields], foot)
}

fn field(edited: &Appearance, field: ColorField) -> El {
    let chosen = edited.color(field);
    let none = field.none_label();
    let default = pressable(
        row().py(4.0),
        format!("none-{}", field.label()),
        none,
        move |s, _| {
            change(s, |edited| edited.set(field, None));
        },
    )
    .checked(chosen.is_none())
    .child(
        text(none)
            .font(font(CAPTION, 400.0))
            .color(if chosen.is_none() {
                accent()
            } else {
                rgb(0x777886)
            })
            .group_color(accent())
            .a11y_hidden(),
    );
    /* The keyboard starts here, or Enter would press the cross. */
    let default = if field == ColorField::Name {
        default.autofocus()
    } else {
        default
    };
    let swatches = PRESETS.map(|(name, preset)| {
        let selected = chosen == Some(preset);
        let swatch = el().size(28.0, 28.0).radius(8.0);
        let key = format!("{}-{name}", field.label());
        let swatch = pressable(swatch, key, name, move |s, _| {
            change(s, |edited| edited.set(field, Some(preset)));
        })
        .help(name)
        .checked(selected)
        .fill(color(Some(preset), Color::WHITE))
        .border(1.0, rgba(0x1c1d24, 0.2));
        if selected {
            swatch
                .box_shadow(ring(4.0, accent()))
                .box_shadow(ring(2.0, rgb(0xf9f9fc)))
        } else {
            swatch
        }
    });
    let mixing = edited
        .mixing
        .filter(|(mixed, _)| *mixed == field)
        .map(|(_, hsv)| hsv);
    let custom = edited.is_custom(field) || mixing.is_some();
    let button = row()
        .h(35.0)
        .pl(9.0)
        .pr(7.0)
        .gap(8.0)
        .items_center()
        .radius(9.0);
    let label = format!("Custom {}", field.label().to_lowercase());
    let custom = pressable(
        button,
        format!("custom-{}", field.label()),
        label,
        move |s, _| {
            change(s, |edited| edited.toggle_mixing(field));
        },
    )
    .expanded(mixing.is_some())
    .border(1.0, if custom { accent() } else { line_bright() })
    .child(
        text("Custom")
            .font(font(CAPTION, 400.0))
            .color(rgb(0x777886))
            .a11y_hidden(),
    )
    .child(
        el().size(27.0, 23.0)
            .radius(5.0)
            .fill(color(chosen, rgb(0xe9e8ee)))
            .border(1.0, rgba(0x1c1d24, 0.2)),
    );
    col()
        .w_full()
        .py(16.0)
        .gap(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text(field.label().to_uppercase())
                        .font(spaced(CAPTION, 500.0, 0.08))
                        .color(rgb(0x777886)),
                )
                .child(default),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(row().gap(7.0).children(swatches))
                .child(custom),
        )
        .children(mixing.map(|hsv| mixer(edited, hsv)))
}

/// How far an arrow key goes to the right and up, as a share of the whole. Farther with Shift.
fn arrow(event: &KeyEvent) -> Option<(f32, f32)> {
    let step = if event.mods.shift { 0.1 } else { 0.01 };
    match event.key {
        Key::Left => Some((-step, 0.0)),
        Key::Right => Some((step, 0.0)),
        Key::Up => Some((0.0, step)),
        Key::Down => Some((0.0, -step)),
        _ => None,
    }
}

/// Mixes a color: a field for saturation and brightness, a bar for the hue, and its code.
fn mixer(edited: &Appearance, [hue, saturation, value]: [f32; 3]) -> El {
    const WIDTH: f32 = 320.0;
    const HEIGHT: f32 = 132.0;
    /* The end of the bar is red again, like its beginning. */
    const LAST_HUE: f32 = 0.9999;
    let shown = |rgb: [u8; 3]| color(Some(rgb), Color::WHITE);
    let pure = shown(from_hsv([hue, 1.0, 1.0]));
    let knob = |x: f32, y: f32, fill: Color| {
        el().absolute(x - 8.0, y - 8.0)
            .size(16.0, 16.0)
            .radius(8.0)
            .fill(fill)
            .border(2.0, Color::WHITE)
            .box_shadow(shadow(1.0, 4.0, rgba(0x000000, 0.45)))
            .inert()
    };
    let across = std::f32::consts::FRAC_PI_2;
    let percent = |share: f32| (share * 100.0).round();
    let plane = el()
        .key("mix-plane")
        .role("slider")
        .role_description_static("2D slider")
        .label("Saturation and brightness")
        .range_value(percent(saturation).into(), 0.0, 100.0)
        .a11y_value(format!(
            "Saturation {}%, brightness {}%",
            percent(saturation),
            percent(value)
        ))
        .size(WIDTH, HEIGHT)
        .radius(10.0)
        .linear_gradient(across, [(0.0, Color::WHITE), (1.0, pure)])
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .linear_gradient(
                    std::f32::consts::PI,
                    [(0.0, rgba(0x000000, 0.0)), (1.0, rgb(0x000000))],
                ),
        )
        .on_drag(|s: &mut Gallery, drag, tx| {
            if drag.phase == DragPhase::Up {
                return;
            }
            tx.instant();
            let (x, y) = (
                (drag.x / WIDTH).clamp(0.0, 1.0),
                (drag.y / HEIGHT).clamp(0.0, 1.0),
            );
            change(s, |edited| {
                edited.mix(|hsv| (hsv[1], hsv[2]) = (x, 1.0 - y))
            });
        })
        .focusable(true)
        .on_key(|s: &mut Gallery, event, tx| {
            let Some((right, up)) = arrow(event) else {
                return false;
            };
            tx.instant();
            change(s, |edited| {
                edited.mix(|hsv| {
                    hsv[1] = (hsv[1] + right).clamp(0.0, 1.0);
                    hsv[2] = (hsv[2] + up).clamp(0.0, 1.0);
                });
            });
            true
        })
        .child(knob(
            saturation * WIDTH,
            (1.0 - value) * HEIGHT,
            shown(from_hsv([hue, saturation, value])),
        ));
    let stops: Vec<(f32, Color)> = (0..=6)
        .map(|step| step as f32 / 6.0)
        .map(|at| (at, shown(from_hsv([at, 1.0, 1.0]))))
        .collect();
    let hues = el()
        .key("mix-hue")
        .role("slider")
        .label("Hue")
        .size(WIDTH, 16.0)
        .radius(8.0)
        .linear_gradient(across, stops)
        .on_drag(|s: &mut Gallery, drag, tx| {
            if drag.phase == DragPhase::Up {
                return;
            }
            tx.instant();
            let hue = (drag.x / WIDTH).clamp(0.0, LAST_HUE);
            change(s, |edited| edited.mix(|hsv| hsv[0] = hue));
        })
        .range_value(f64::from(hue * 360.0), 0.0, 360.0)
        .focusable(true)
        .on_key(|s: &mut Gallery, event, tx| {
            let Some((right, up)) = arrow(event) else {
                return false;
            };
            tx.instant();
            change(s, |edited| {
                edited.mix(|hsv| hsv[0] = (hsv[0] + right + up).clamp(0.0, LAST_HUE));
            });
            true
        })
        .child(knob(hue * WIDTH, 8.0, pure));
    let code = text_input(&edited.hex, mono(CONTROL))
        .key("mix-code")
        .label("Color code")
        .single_line()
        .w(110.0)
        .h(36.0)
        .px(10.0)
        .align_y(rune::Align::Center)
        .radius(9.0)
        .fill(Color::WHITE)
        .border(1.0, line_bright())
        .color(ink())
        .selection_color(selected_text())
        .max_len(7)
        .select_all_on_focus(true)
        .on_edit_opt(|s: &mut Gallery| match &mut s.dialog {
            Some(Dialog::Appearance(edited)) => Some(&mut edited.hex),
            _ => None,
        })
        .on_input_change(|s: &mut Gallery, _| change(s, Appearance::typed_hex));
    row()
        .w_full()
        .gap(16.0)
        .items_start()
        .child(col().gap(12.0).child(plane).child(hues))
        .child(code)
}
