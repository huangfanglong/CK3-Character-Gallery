//! The small display in the corner of the screen while the gallery's capture window records the
//! game. It takes no clicks and is not part of the recording.

use capture::cue::{self, Cue};
use rune::{
    Align, App, Cx, Cycle, DisplayTarget, El, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, ScreenEdge, col, el, row, text,
};

use crate::live::Status;
use crate::ui::icons::{CHECK, icon};
use crate::ui::theme::*;
use crate::windows::{display_of, settle_overlay};

const TITLE: &str = "CK3 capture status";
const SIZE: (f32, f32) = (304.0, 72.0);
const MARGIN: f32 = 24.0;

pub struct Shown {
    status: Status,
    hotkey: &'static str,
    /// Milliseconds since 1970 at which it disappears by itself.
    until: Option<i64>,
    /// Whether the window has the right styles.
    settled: bool,
    window: Option<OverlayHandle<Shown>>,
}

/// The gallery's side of the display.
#[derive(Default)]
pub struct Hud {
    window: Option<OverlayHandle<Shown>>,
    hotkey: &'static str,
    /// The window that is recorded.
    game: isize,
    status: Option<Status>,
}

impl Hud {
    pub fn new<S: 'static>(app: &mut App<S>) -> Hud {
        let options = OverlayOptions {
            level: OverlayLevel::AboveOverlays,
            input: OverlayInput::None,
            exclude_from_capture: true,
            ..Default::default()
        };
        let mut spec = OverlaySpec::new(TITLE, SIZE, view).options(options);
        spec.poll = Some(|shown, _, _| {
            shown.settled = shown.settled || settle_overlay(TITLE);
            let over = shown.until.is_some_and(|until| archive::now() >= until);
            if over {
                shown.until = None;
                shown.status = Status::Hidden;
                if let Some(window) = &shown.window {
                    window.hide();
                }
            }
            over
        });
        let hidden = Shown {
            status: Status::Hidden,
            hotkey: "",
            until: None,
            settled: false,
            window: None,
        };
        let window = app.overlay(spec, hidden);
        let itself = window.clone();
        window.update(move |shown, _| shown.window = Some(itself));
        Hud {
            window: Some(window),
            hotkey: "",
            game: 0,
            status: None,
        }
    }

    /// Gets ready for a recording.
    pub fn arm(&mut self, hwnd: isize, hotkey: &'static str) {
        (self.game, self.hotkey) = (hwnd, hotkey);
        self.place();
    }

    /// The display belongs in the corner of the game's screen.
    pub fn place(&self) {
        let Some(window) = &self.window else { return };
        if let Some(display) = display_of(self.game).and_then(|display| display.id) {
            window.set_display(DisplayTarget::Id(display));
        }
        window.set_placement(Some(OverlayPlacement::Edge {
            edge: ScreenEdge::Top,
            margin: MARGIN,
            align: Align::End,
            inset: MARGIN,
        }));
    }

    pub fn show(&mut self, status: Status) {
        if self.status.as_ref() == Some(&status) {
            return;
        }
        let sound = match status {
            Status::Recording { .. } => Some(Cue::Start),
            Status::Saving => Some(Cue::Stop),
            Status::Saved => Some(Cue::Success),
            Status::Failed(_) => Some(Cue::Failure),
            _ => None,
        };
        self.status = Some(status.clone());
        let Some(window) = &self.window else { return };
        if let Some(sound) = sound {
            cue::play(sound);
        }
        let visible_ms = match status {
            Status::Saved => Some(2200),
            Status::Failed(_) => Some(4500),
            _ => None,
        };
        let is_hidden = status == Status::Hidden;
        let hotkey = self.hotkey;
        window.update(move |shown, tx| {
            let until = visible_ms.map(|ms| archive::now() + ms);
            if let Some(ms) = visible_ms {
                tx.wake_after(std::time::Duration::from_millis(ms as u64 + 20));
            }
            (shown.status, shown.hotkey, shown.until) = (status, hotkey, until);
        });
        if is_hidden {
            window.hide()
        } else {
            window.show()
        }
    }
}

/// Minutes and seconds, such as 00:07.
pub fn clock(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

const PULSE: Cycle = Cycle {
    period: 1.0,
    phase: 0.0,
    stops: &[(0.0, 1.0), (0.5, 0.45), (1.0, 1.0)],
    still: 1.0,
    fps: 30.0,
};

pub fn pulsing(element: El) -> El {
    element.cycle(PULSE)
}

fn view(shown: &Shown, cx: &mut Cx<Shown>) -> El {
    let now = cx.unix_ms();
    let hotkey = shown.hotkey;
    /* The colors of the border, the stripe at the left and the mark. */
    let amber = [0x8e7144, 0xc18b49, 0xd3a45c];
    let (label, detail, colors, time) = match &shown.status {
        Status::Hidden => return el(),
        Status::Starting => (
            "STARTING",
            "Preparing video encoder".to_owned(),
            amber,
            None,
        ),
        Status::Armed => ("READY", format!("{hotkey} to record"), amber, None),
        Status::Recording { since, .. } => (
            "REC",
            format!("{hotkey} to stop"),
            [0xa95248, 0xcf5c50, 0xee685b],
            Some(now - *since as i64),
        ),
        Status::Searching { until } => (
            "LOOP",
            format!("{hotkey} again to finish now"),
            amber,
            Some(*until as i64 - now + 999),
        ),
        Status::Saving => (
            "SAVING",
            "Encoding live portrait".into(),
            [0x9b774e, 0xc18b49, 0xdc9d55],
            None,
        ),
        Status::Saved => (
            "SAVED",
            "Portrait added to gallery".into(),
            [0x628264, 0x739b72, 0x86b584],
            None,
        ),
        Status::Failed(message) => (
            "CAPTURE FAILED",
            message.clone(),
            [0xa85749, 0xc25f4c, 0xe87762],
            None,
        ),
    };
    let [border, stripe, color] = colors.map(rgb);
    if time.is_some() {
        cx.wake_at_unix(now - now.rem_euclid(250) + 250);
    }
    let dot = el().size(10.0, 10.0).radius(5.0).fill(color);
    let ring = row()
        .size(20.0, 20.0)
        .ml(3.0)
        .center()
        .radius(10.0)
        .border(1.0, color);
    let mark = match shown.status {
        Status::Saved => ring.child(icon(&CHECK, 13.0, color)),
        Status::Failed(_) => ring.child(text("!").font(font(CONTROL, 800.0)).color(color)),
        Status::Armed => ring.child(dot),
        _ => pulsing(ring.child(dot)),
    };
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(
            text(label)
                .font(spaced(CAPTION, 700.0, 0.16))
                .color(rgb(0xf2e7d3))
                .truncate(),
        )
        .child(
            text(detail)
                .font(font(MICRO, 500.0))
                .color(rgb(0xaeb8ae))
                .truncate(),
        );
    let time = time.map(|time| {
        text(clock(time))
            .font(rune::tok::TextStyle::new(BODY, 700.0).mono())
            .color(rgb(0xfff4e8))
            .min_w(43.0)
            .align(Align::End)
    });
    el().w_full().h_full().padding(4.0).child(
        row()
            .key("status")
            .role("status")
            .label(format!("{label}: capture status"))
            .grow(1.0)
            .h_full()
            .px(12.0)
            .gap(10.0)
            .items_center()
            .radius(3.0)
            .fill(rgba(0x0e1310, 0.94))
            .border(1.0, border)
            .box_shadow(shadow(5.0, 18.0, rgba(0x000000, 0.42)))
            .child(
                el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .w(3.0)
                    .fill(stripe),
            )
            .child(mark)
            .child(words)
            .children(time),
    )
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn the_clock_counts_whole_seconds() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(7_999), "00:07");
        assert_eq!(clock(65_000), "01:05");
        assert_eq!(clock(-300), "00:00");
    }
}
