//! Line icons on a 24-point grid, drawn in the color of their element.

use rune::{Color, El, Icon};

macro_rules! line_icons {
    ($($name:ident = $body:literal;)*) => {
        $(pub static $name: Icon = Icon {
            name: concat!("bloodline-", stringify!($name)),
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>",
            ),
        };)*
    };
}

line_icons! {
    APPLY = r#"<path d="M12 21V9m-5 5 5-5 5 5M5 4h14"/>"#;
    ARROW = r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#;
    CAMERA = r#"<path d="M4 7h4l2-3h4l2 3h4v12H4z"/><circle cx="12" cy="13" r="4"/>"#;
    CHECK = r#"<path d="m5 12 4 4L19 6"/>"#;
    CHEVRON = r#"<path d="m7 10 5 5 5-5"/>"#;
    CLOSE = r#"<path d="m6 6 12 12M18 6 6 18"/>"#;
    COLUMNS = r#"<rect x="3" y="5" width="5" height="14" rx="1"/><rect x="10" y="5" width="5" height="14" rx="1"/><rect x="17" y="5" width="4" height="14" rx="1"/>"#;
    COPY = r#"<rect x="8" y="8" width="10" height="10" rx="2"/><path d="M6 16H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#;
    DONE = r#"<path stroke-width="2.6" d="m5 12 4 4L19 6"/>"#;
    DOWNLOAD = r#"<path d="M12 4v11M8 11l4 4 4-4M5 20h14"/>"#;
    EDIT = r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4z"/>"#;
    GRID = r#"<rect x="4" y="4" width="6" height="6" rx="1"/><rect x="14" y="4" width="6" height="6" rx="1"/><rect x="4" y="14" width="6" height="6" rx="1"/><rect x="14" y="14" width="6" height="6" rx="1"/>"#;
    HELP = r#"<circle cx="12" cy="12" r="9"/><path d="M9.7 9a2.4 2.4 0 0 1 4.6 1c0 2-2.3 2-2.3 4M12 17h.01"/>"#;
    LIST = r#"<path d="M8 6h12M8 12h12M8 18h12"/><path d="M4 6h.01M4 12h.01M4 18h.01"/>"#;
    MORE = r#"<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>"#;
    MOTION = r#"<path d="m9 7 8 5-8 5z"/><path d="M4 8v8M2 10v4"/>"#;
    PALETTE = r#"<path d="M12 3a9 9 0 0 0 0 18h1.5a2 2 0 0 0 0-4H12a2 2 0 0 1 0-4h3a6 6 0 0 0 0-12z"/><circle cx="7.5" cy="10.5" r=".8"/><circle cx="9" cy="6.8" r=".8"/><circle cx="13" cy="6" r=".8"/>"#;
    PLUS = r#"<path d="M12 5v14M5 12h14"/>"#;
    RECORD = r#"<circle cx="12" cy="12" r="6"/>"#;
    SEARCH = r#"<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>"#;
    SLIDERS = r#"<path d="M4 6h16M7 12h10M10 18h4"/>"#;
    SPINNER = r#"<path stroke-width="2.6" d="M12 4a8 8 0 1 0 8 8"/>"#;
    STAR = r#"<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-2.9-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"/>"#;
    TRASH = r#"<path d="M4 7h16M9 7V4h6v3M7 7l1 13h8l1-13M10 11v5M14 11v5"/>"#;
    WARNING = r#"<path d="M12 4 21 20H3z"/><path d="M12 9v5M12 17h.01"/>"#;
}

pub static STAR_FILLED: Icon = Icon {
    name: "bloodline-star-filled",
    view: 24.0,
    body: r#"<path fill="currentColor" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-2.9-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"/>"#,
};

pub fn icon(shape: &'static Icon, size: f32, color: Color) -> El {
    rune::icon(shape, size).color(color).a11y_hidden()
}

pub fn star(filled: bool, size: f32, color: Color) -> El {
    icon(if filled { &STAR_FILLED } else { &STAR }, size, color)
}
