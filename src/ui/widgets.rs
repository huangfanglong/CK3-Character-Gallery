//! Buttons, fields and other small parts that several screens share.

use rune::{Color, El, Icon, TextEdit, Tx, col, el, row, text, text_input};
use rune_kit_core::{ScrollBar, ScrollBarStyle};

use super::icons::{ARROW, CLOSE, icon};
use super::theme::*;
use crate::gallery::Gallery;

pub type Press = fn(&mut Gallery, &mut Tx);

/// Something to press: named for screen readers, reachable with the keyboard, lights up its
/// `group_*` children while the pointer is on it.
pub fn pressable(
    element: El,
    key: impl Into<String>,
    label: impl Into<String>,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    element
        .key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .hover_group()
        .press_on_return()
        .on_press(press)
}

pub fn icon_button(
    key: impl Into<String>,
    shape: &'static Icon,
    size: f32,
    label: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    icon_button_with(
        key,
        icon(shape, 16.0, rgb(0x757682)).group_color(ink()),
        size,
        label,
        press,
    )
}

/// An icon button around an icon that was turned or colored first.
pub fn icon_button_with(
    key: impl Into<String>,
    icon: El,
    size: f32,
    label: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    let button = row()
        .size(size, size)
        .center()
        .radius(10.0)
        .press_scale(0.93);
    pressable(button, key, label, press)
        .help(label)
        .hover_fill(rgba(0xffffff, 0.75))
        .child(icon)
}

fn button(key: &str, label: &str, press: impl Fn(&mut Gallery, &mut Tx) + 'static) -> El {
    let button = row().min_h(36.0).px(12.0).gap(7.0).center().radius(11.0);
    pressable(button, key, label, press)
}

fn button_text(label: &str, weight: f32, color: Color) -> El {
    text(label)
        .font(font(CAPTION, weight))
        .color(color)
        .a11y_hidden()
}

pub fn outline_button(
    key: &str,
    label: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    button(key, label, press)
        .border(1.0, line_bright())
        .hover_border(rgb(0xc8c4d4))
        .hover_fill(Color::WHITE)
        .child(button_text(label, 400.0, rgb(0x62636f)).group_color(ink()))
}

pub fn primary_button(
    key: &str,
    label: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    button(key, label, press)
        .fill(dark_button())
        .hover_fill(rgb(0x373243))
        .child(button_text(label, 700.0, Color::WHITE))
}

/// A primary button with an icon behind its label.
pub fn primary_button_with(
    key: &str,
    label: &str,
    shape: &'static Icon,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    primary_button(key, label, press).child(icon(shape, 16.0, Color::WHITE))
}

pub fn danger_button(
    key: &str,
    label: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    button(key, label, press)
        .px(14.0)
        .fill(rgb(0xa34f46))
        .hover_fill(rgb(0xb75c51))
        .child(button_text(label, 700.0, rgb(0xfff2ec)))
}

/// The dark button that starts a new record.
pub fn new_record(key: &str, shape: &'static Icon, label: &str, press: Press) -> El {
    let button = row()
        .h(42.0)
        .px(15.0)
        .gap(8.0)
        .items_center()
        .justify_center()
        .radius(13.0);
    pressable(button, key, label, press)
        .fill(rgb(0x1d1e26))
        .hover_fill(rgb(0x302d43))
        .press_scale(0.98)
        .box_shadow(shadow(6.0, 16.0, rgba(0x1d1e26, 0.14)))
        .child(icon(shape, 15.0, Color::WHITE))
        .child(
            text(label)
                .font(font(CONTROL, 680.0))
                .color(Color::WHITE)
                .a11y_hidden(),
        )
}

pub fn eyebrow(content: &str, color: Color) -> El {
    text(content).font(spaced(MICRO, 720.0, 0.14)).color(color)
}

pub fn tag(name: &str) -> El {
    row()
        .px(6.0)
        .py(3.0)
        .radius(6.0)
        .fill(rgb(0xeeebf3))
        .child(text(name).font(font(CAPTION, 600.0)).color(rgb(0x6f687e)))
}

/// A gray surface with round corners that holds a few choices of which one is active.
pub fn segments() -> El {
    row()
        .w_full()
        .padding(3.0)
        .gap(3.0)
        .radius(11.0)
        .fill(rgb(0xe9e8ee))
        .border(1.0, rgba(0x1c1d24, 0.055))
}

pub fn segment(
    key: String,
    label: &str,
    height: f32,
    active: bool,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    let color = if active { ink() } else { muted() };
    let segment = pressable(row().min_h(height).center().radius(8.0), key, label, press)
        .role("tab")
        .checked(active)
        .child(
            text(label)
                .font(font(BODY, 620.0))
                .color(color)
                .group_color(ink())
                .a11y_hidden(),
        );
    if active {
        segment
            .fill(Color::WHITE)
            .box_shadow(shadow(2.0, 7.0, rgba(0x201e2c, 0.08)))
    } else {
        segment
    }
}

pub fn divider() -> El {
    el().w_full().h(1.0).fill(line())
}

/// Slim gray bars over the scrolled content.
pub fn slim_scroll_bar(viewport: El) -> El {
    viewport.scroll_bar_styled(
        ScrollBarStyle::native(rgb(0xcfced8), rgb(0xaaa8b8))
            .inside()
            .width(4.0)
            .hover_width(6.0),
    )
}

/// The field of a dialog, with its label above.
pub fn dialog_field(
    label: &str,
    edit: &TextEdit,
    placeholder: &str,
    max_len: usize,
    edited: impl for<'a> Fn(&'a mut Gallery) -> Option<&'a mut TextEdit> + 'static,
    submit: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    col().w_full().gap(8.0).child(field_label(label)).child(
        text_input(edit, font(READING, 400.0))
            .key("dialog-name")
            .label(label)
            .single_line()
            .w_full()
            .h(43.0)
            .px(11.0)
            .align_y(rune::Align::Center)
            .radius(11.0)
            .fill(Color::WHITE)
            .border(
                1.0,
                if edit.focused {
                    rgb(0x9a8deb)
                } else {
                    line_bright()
                },
            )
            .focus_within_ring(3.0, 1.0, rgba(0x6c5ce7, 0.26))
            .selection_color(selected_text())
            .color(ink())
            .placeholder(placeholder, rgb(0xa1a2ad))
            .max_len(max_len)
            .select_all_on_focus(true)
            .autofocus()
            .on_edit_opt(edited)
            .on_submit(submit),
    )
}

pub fn field_label(label: &str) -> El {
    text(label.to_uppercase())
        .font(spaced(CAPTION, 650.0, 0.04))
        .color(rgb(0x777886))
}

/// A row that leads on to another dialog.
pub fn entry(
    key: &str,
    shape: &'static Icon,
    label: &str,
    detail: &str,
    press: impl Fn(&mut Gallery, &mut Tx) + 'static,
) -> El {
    let names = col()
        .grow(1.0)
        .gap(3.0)
        .child(
            text(label)
                .font(font(CONTROL, 700.0))
                .color(rgb(0x555662))
                .group_color(ink()),
        )
        .child(text(detail).font(font(BODY, 400.0)).color(muted()));
    pressable(
        row().w_full().px(11.0).py(10.0).gap(10.0).items_center(),
        key,
        label,
        press,
    )
    .radius(13.0)
    .fill(rgba(0xffffff, 0.55))
    .border(1.0, line())
    .hover_fill(Color::WHITE)
    .hover_border(rgb(0xc8c4d4))
    .child(icon(shape, 16.0, rgb(0x555662)).group_color(ink()))
    .child(names)
    .child(icon(&ARROW, 16.0, rgb(0x555662)).group_color(ink()))
}

pub fn close_button(press: impl Fn(&mut Gallery, &mut Tx) + 'static) -> El {
    icon_button_with(
        "dialog-close",
        icon(&CLOSE, 16.0, muted()).group_color(ink()),
        32.0,
        "Close",
        press,
    )
    .hover_fill(rgb(0xeae8f0))
}
