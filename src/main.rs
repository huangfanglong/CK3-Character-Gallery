//! The Bloodline Index: a local archive for Crusader Kings III character portraits and DNA.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture_window;
mod dock;
mod gallery;
mod hud;
mod instance;
mod live;
mod sample;
#[cfg(test)]
mod tests;
mod ui;
mod windows;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use live_link::LiveLink;
use rune::{App, AppSpec, ColorScheme, Titlebar};

use dock::{Dock, Surface};
use gallery::{Gallery, Saver, on_key, poll};
use hud::Hud;
use instance::Instance;
use ui::theme::{FAMILIES, FONT};

const TITLE: &str = "The Bloodline Index";
const SIZE: (f32, f32) = (1540.0, 960.0);

/// How long closing may take. An archive with many characters on a slow disk needs a moment.
const CLOSING_LIMIT: Duration = Duration::from_secs(20);

/// Where the archive is. Development builds keep one of their own in the project folder, and
/// tests choose another place.
fn data_dir() -> PathBuf {
    const FOLDER: &str = "character_gallery_data";
    #[cfg(debug_assertions)]
    {
        if let Some(folder) = std::env::var_os("CK3_GALLERY_TEST_DATA_DIRECTORY") {
            return folder.into();
        }
        if rune::is_headless() {
            return std::env::temp_dir().join(format!("ck3-gallery-{}", std::process::id()));
        }
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(FOLDER)
    }
    #[cfg(not(debug_assertions))]
    {
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        roaming.join("CK3 Character Gallery").join(FOLDER)
    }
}

/// The gallery without the windows over the game, which tests cannot have.
fn app(data_dir: PathBuf, size: (f32, f32)) -> App<Gallery> {
    let spec = AppSpec::<Gallery> {
        fonts: &[FONT],
        families: FAMILIES,
        min_size: Some((1080.0, 700.0)),
        setup: Some(|s, waker| {
            s.portraits.set_waker(waker);
            s.open_archive();
        }),
        poll: Some(poll),
        ..AppSpec::without_init(TITLE, size, ui::view)
    };
    let app = App::new(spec)
        .color_scheme(ColorScheme::Light)
        .titlebar(Titlebar::new(ui::TITLE_BAR))
        .centered()
        .on_key_capture(on_key)
        .on_quit(|s, tx| s.commit_title(tx))
        .on_quit_cleanup(CLOSING_LIMIT, |s, cleanup, _| {
            /* The last save may still be on its way, and DNA that is being written to the game
            is finished first. */
            s.dock.shut_down();
            let saver = s.saver.clone();
            std::thread::spawn(move || {
                saver.finish(CLOSING_LIMIT);
                cleanup.finish();
            });
        });
    let handle = app.handle();
    app.init(move || Gallery::new(data_dir, handle, Arc::new(Saver::new())))
}

fn main() {
    let data_dir = data_dir();
    if rune::is_headless() {
        return app(data_dir, SIZE).run();
    }
    let Some(instance) = Instance::claim(&data_dir) else {
        println!("The gallery is already open. Its window comes to the front instead.");
        return;
    };
    /* Development builds have an archive of their own. */
    while !cfg!(debug_assertions) && instance::is_older_version_open() {
        let message = "An older version of the gallery is still open. Close it first. Otherwise both would overwrite each other's changes.";
        if !windows::ask_to_retry(message) {
            return;
        }
    }
    let instance = Rc::new(instance);
    let link = LiveLink::new(data_dir.join("live-layout-cache.json"));
    let mut app = app(data_dir, windows::fitting_size(SIZE));
    let handle = app.handle();
    let surface = Surface::new(&mut app, handle.clone());
    let hud = Hud::new(&mut app);
    handle.update(move |s, _| {
        s.dock = Dock::new(Some(surface), Some(link));
        s.hud = hud;
    });
    app.on_window(move |_| {
        if let Some(hwnd) = windows::own_window(TITLE) {
            instance.mark_window(hwnd as isize);
        }
    })
    .run();
}
