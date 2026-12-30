//! Adding, framing, choosing and deleting portraits.

use capture::testing::video;
use capture::testing::window::{TestWindow, create, wide};
use rune::{ClipboardImage, Key, PlayerState};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNA, SW_SHOWNOACTIVATE, ShowWindow,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

use super::*;
use crate::gallery::{Dialog, Picture, PictureSize, Source};

/// A picture whose left half is red and whose right half is blue.
fn copied_picture() -> ClipboardContent {
    let row = (0..90).flat_map(|x| {
        if x < 45 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    let rgba: Vec<u8> = row.collect::<Vec<u8>>().repeat(60);
    let image = ClipboardImage::from_rgba(90, 60, &rgba).unwrap();
    ClipboardContent::default().with_image(image)
}

/// 60 × 40 with two pictures of 80 and 120 milliseconds.
fn gif() -> Vec<u8> {
    let mut gif = b"GIF89a\x3C\x00\x28\x00\x80\x00\x00\xFF\x00\x00\x00\x00\xFF".to_vec();
    gif.extend(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
    for (delay, pixel) in [(8, 0x44), (12, 0x4C)] {
        gif.extend([0x21, 0xF9, 4, 0, delay, 0, 0, 0]);
        gif.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, pixel, 1, 0]);
    }
    gif.push(0x3B);
    gif
}

fn images(test: &Test, id: &str) -> Vec<PathBuf> {
    let character = test.s().character(id).unwrap();
    character
        .images
        .iter()
        .map(|i| archive::resolve_image(&test.s().data_dir, i))
        .collect()
}

/// How many picture files the archive has.
fn files(s: &Gallery) -> usize {
    fn count(folder: &Path) -> usize {
        let Ok(entries) = fs::read_dir(folder) else {
            return 0;
        };
        entries
            .map(|entry| entry.unwrap().path())
            .map(|path| if path.is_dir() { count(&path) } else { 1 })
            .sum()
    }
    count(&s.data_dir.join("images"))
}

fn with_portraits(id: &str, count: usize) -> Test {
    let png = |index| [&b"\x89PNG"[..], &[index as u8]].concat();
    with_files(id, "png", &(0..count).map(png).collect::<Vec<_>>())
}

/// A gallery in which this character has these files as portraits.
fn with_files(id: &str, extension: &str, files: &[Vec<u8>]) -> Test {
    let mut collections = court();
    let place = collections[0]
        .characters
        .iter()
        .position(|c| c.id == id)
        .unwrap();
    Test::unopened(|data_dir| {
        for bytes in files {
            let file = archive::save_portrait(data_dir, id, bytes, extension).unwrap();
            collections[0].characters[place]
                .images
                .push(file.display().to_string());
        }
        archive::save(data_dir, &collections).unwrap();
    })
    .opened()
}

#[test]
fn a_copied_picture_is_framed_and_becomes_the_cover() {
    let mut test = with_portraits("m", 1);
    test.click("card-m");
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.rt.update(|s, _| match &mut s.dialog {
        /* The left edge, where only red is. */
        Some(Dialog::Crop(crop)) => {
            crop.zoom_to(3.0);
            crop.grab();
            crop.drag(9999.0, 0.0);
        }
        _ => unreachable!(),
    });
    test.click("dialog-confirm");
    test.says("Clipboard portrait added.");
    let images = images(&test, "m");
    assert_eq!(
        (images.len(), test.s().character("m").unwrap().cover_index),
        (2, 0)
    );
    let Ok(Source::Still {
        rgba,
        width,
        height,
    }) = Source::read_file(&images[0])
    else {
        panic!("the portrait cannot be read");
    };
    assert_eq!((width, height), (450, 450));
    assert!(rgba.chunks(4).all(|pixel| pixel == [255, 0, 0, 255]));
    assert_eq!(test.saved()[0].characters[2].images.len(), 2);
}

#[test]
fn a_copied_picture_starts_a_character_when_none_is_open() {
    let mut test = Test::open(&court());
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::NewCharacter { .. }))
    });
    test.write("Olga");
    test.press(Key::Enter);
    test.until("the character is saved", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.click("dialog-confirm");
    test.says("Clipboard portrait added.");
    assert_eq!(test.s().selected_character().unwrap().name, "Olga");
    assert_eq!(test.saved()[0].characters[3].images.len(), 1);
}

#[test]
fn a_picture_can_be_added_while_the_character_is_named() {
    let mut test = Test::open(&court());
    test.ctrl('n');
    test.write("Olga");
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.until("the picture is there", |s| {
        matches!(
            s.dialog,
            Some(Dialog::NewCharacter {
                portrait: Some(_),
                ..
            })
        )
    });
    test.press(Key::Enter);
    test.until("the character is saved", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    assert_eq!(test.s().selected_character().unwrap().name, "Olga");
}

#[test]
fn a_moving_picture_keeps_moving() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.ctrl('v');
    test.clipboard_with(&copied_picture(), Some(&gif()));
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    let Some(Dialog::Crop(crop)) = &test.s().dialog else {
        unreachable!()
    };
    assert_eq!(crop.output(), "Output: 450 × 450 animated GIF · 2 frames");
    test.click("dialog-confirm");
    test.says("Clipboard portrait added.");
    let file = images(&test, "m").remove(0);
    assert_eq!(file.extension().unwrap(), "gif");
    let info = archive::inspect_gif(&fs::read(file).unwrap()).unwrap();
    assert_eq!(
        (info.width, info.height, info.frames, info.animated),
        (450, 450, 2, true)
    );
}

#[test]
fn a_cancelled_frame_leaves_nothing_behind() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.rt.click("dialog-confirm");
    test.rt.update(|s, tx| s.close_dialog(tx));
    /* The gallery only hears of the finished file with its next frame. */
    let start = Instant::now();
    while files(test.s()) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "nothing was saved"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    test.until("the file is gone", |s| files(s) == 0);
    assert!(test.s().character("m").unwrap().images.is_empty());
}

/// Framing a long moving picture takes a while.
#[test]
fn a_cancelled_frame_is_not_mistaken_for_the_next_one() {
    let mut test = Test::open(&court());
    let plain = |level: u8| Source::Still {
        rgba: [level, level, level, 255].repeat(600 * 600).into(),
        width: 600,
        height: 600,
    };
    test.rt.update(move |s, tx| {
        s.start_crop(plain(40), "m".into());
        s.save_crop(tx);
        s.close_dialog(tx);
        s.start_crop(plain(220), "m".into());
        s.save_crop(tx);
    });
    test.says("Clipboard portrait added.");
    test.until("the first one is gone", |s| files(s) == 1);
    let images = images(&test, "m");
    let Ok(Source::Still { rgba, .. }) = Source::read_file(&images[0]) else {
        panic!("the portrait cannot be read");
    };
    assert_eq!((images.len(), rgba[0]), (1, 220));
}

#[test]
fn a_portrait_that_cannot_be_saved_does_not_stay() {
    let mut test = with_portraits("m", 1);
    test.click("card-m");
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.break_saving(true);
    test.click("dialog-confirm");
    test.says("could not be saved");
    assert_eq!(test.s().character("m").unwrap().images.len(), 1);
    test.until("the new file is gone", |s| files(s) == 1);
}

#[test]
fn there_is_room_for_five_portraits() {
    let mut test = with_portraits("m", 5);
    test.click("card-m");
    test.ctrl('v');
    test.clipboard(&copied_picture());
    test.says("This character already has 5 portrait variants.");
    assert!(test.s().dialog.is_none());
    test.click("add-variant");
    test.says("This character already has 5 portrait variants.");
    assert!(test.rt.file_dialog().is_none());
}

/// Both are chosen while there is still room for one.
#[test]
fn a_sixth_portrait_is_refused_even_if_it_was_chosen_in_time() {
    let mut test = with_portraits("m", 4);
    test.click("card-m");
    for name in ["fifth.png", "sixth.png"] {
        let file = test.folder.join(name);
        fs::write(&file, name).unwrap();
        test.rt.update(|s, tx| s.choose_portrait(tx));
        test.rt.resolve_file_dialog(Some(file)).unwrap();
    }
    test.says("This character already has 5 portrait variants.");
    test.until("the surplus file is gone", |s| files(s) == 5);
    assert_eq!(images(&test, "m").len(), 5);
}

/// A picture is only decoded as large as it is shown, and the window can move to a display that
/// shows it larger.
#[test]
fn a_picture_is_sharp_on_every_display() {
    let white = vec![255; 450 * 450 * 4];
    let test = with_files("m", "png", &[crate::gallery::png(&white).unwrap()]);
    let file = images(&test, "m").remove(0);
    let width = |scale| {
        let picture = test.s().portraits.picture(&file, PictureSize::Card, scale);
        let Some(Picture::Still(image)) = picture else {
            panic!("it does not move");
        };
        image.wait().unwrap();
        image.pixels().to_rgba().unwrap().0
    };
    assert_eq!([1.0, 1.25, 1.0].map(width), [360, 450, 360]);
}

#[test]
fn a_file_is_added_as_it_is() {
    let mut test = Test::open(&court());
    test.click("card-m");
    test.click("quick-portrait");
    let file = test.folder.join("Portrait.PNG");
    fs::write(&file, b"\x89PNG picture").unwrap();
    test.rt.resolve_file_dialog(Some(file)).unwrap();
    test.says("Portrait variant added.");
    assert_eq!(
        fs::read(&images(&test, "m")[0]).unwrap(),
        b"\x89PNG picture"
    );
}

#[test]
fn a_picture_that_was_read_too_late_replaces_nothing() {
    let mut test = Test::open(&court());
    let file = test.folder.join("moving.gif");
    fs::write(&file, gif()).unwrap();
    test.click("card-m");
    test.click("quick-portrait");
    test.rt.resolve_file_dialog(Some(file)).unwrap();
    test.rt.update(|s, _| s.manage());
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(10));
        test.frames();
    }
    assert!(matches!(test.s().dialog, Some(Dialog::Manage { .. })));
}

#[test]
fn files_that_are_too_large_are_refused() {
    let test = Test::open(&court());
    let file = test.folder.join("large.png");
    fs::File::create(&file)
        .unwrap()
        .set_len(50 * 1024 * 1024 + 1)
        .unwrap();
    assert!(Source::read_file(&file).is_err_and(|error| error.contains("50 MB")));
}

#[test]
fn a_copied_file_is_used_like_a_copied_picture() {
    let mut test = Test::open(&court());
    let file = test.folder.join("moving.gif");
    fs::write(&file, gif()).unwrap();
    test.click("card-m");
    test.ctrl('v');
    test.clipboard(&ClipboardContent::default().with_files([file.clone()]));
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.press(Key::Escape);
    test.ctrl('v');
    test.clipboard(&ClipboardContent::new(format!("\"{}\"", file.display())));
    test.until("the picture is there", |s| {
        matches!(s.dialog, Some(Dialog::Crop(_)))
    });
    test.press(Key::Escape);
    test.ctrl('v');
    test.clipboard(&ClipboardContent::default().with_files([PathBuf::from("C:\\notes.txt")]));
    test.says("The copied file is not a supported image.");
}

#[test]
fn the_cover_is_changed_on_the_card() {
    let mut test = with_portraits("a", 3);
    let (x, y) = test.rt.find("card-a").unwrap();
    test.rt.pointer_move(x, y);
    test.frames();
    test.click("Next cover portrait");
    assert_eq!(test.s().character("a").unwrap().cover_index, 1);
    test.click("Previous cover portrait");
    test.click("Previous cover portrait");
    assert_eq!(
        test.s().character("a").unwrap().cover_index,
        2,
        "it goes around"
    );
    assert_eq!(test.s().selected, None);
    test.s().saver.finish(Duration::from_secs(5));
    assert_eq!(test.saved()[0].characters[1].cover_index, 2);
}

#[test]
fn a_portrait_is_deleted_with_its_file() {
    let mut test = with_portraits("m", 3);
    test.click("card-m");
    test.click("variant-0");
    test.press(Key::Delete);
    assert!(matches!(test.s().dialog, Some(Dialog::DeletePortrait)));
    test.press(Key::Enter);
    test.says("Portrait variant deleted.");
    assert_eq!(files(test.s()), 2);
    assert_eq!(test.saved()[0].characters[2].images.len(), 2);

    test.break_saving(true);
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("could not be saved");
    assert_eq!((files(test.s()), images(&test, "m").len()), (2, 2));
}

#[test]
fn deleting_a_character_deletes_its_portraits() {
    let mut test = with_portraits("m", 2);
    test.click("card-m");
    test.press(Key::Delete);
    test.press(Key::Enter);
    test.says("Character record deleted.");
    test.until("the files are gone", |s| files(s) == 0);
}

/// The gallery and the game as real windows, on a desktop that nobody sees.
#[test]
fn portraits_stand_still_behind_the_game() {
    /// Whether the portraits move after this time, and whether the gallery will look again.
    fn after(test: &mut Test, seconds: f64) -> (bool, bool) {
        test.rt.frame_after_gap(seconds);
        let moves = test.s().loops_play();
        assert_eq!(test.rt.animated_images_paused(), !moves);
        (moves, test.rt.next_wake().is_some())
    }
    let desktop = TestWindow::open("Another program", 100, 50, |_| {});
    let checks = desktop.spawn(|| {
        let mut test = with_portraits("m", 1);
        let open = |title, style, width| create(&wide(title), style | WS_VISIBLE, width, width / 2);
        let show = |window: HWND, how| unsafe {
            ShowWindow(window, how);
        };
        let gallery = open(crate::TITLE, WS_OVERLAPPEDWINDOW, 400);
        assert_eq!(after(&mut test, 0.0), (true, true), "there is no game");
        let game = open("Crusader Kings III", WS_POPUP, 700);
        assert_eq!(after(&mut test, 0.5), (false, true), "the game covers it");
        show(game, SW_HIDE);
        assert_eq!(after(&mut test, 0.5), (true, true), "the game is gone");
        show(game, SW_SHOWNA);
        assert_eq!(after(&mut test, 0.5), (false, true), "the game is back");

        test.rt.window_focus(true);
        assert!(after(&mut test, 0.0).0, "the gallery comes to the front");
        assert_eq!(after(&mut test, 0.5), (true, false), "it stays there");
        test.rt.window_focus(false);
        assert_eq!(after(&mut test, 0.0), (false, true), "the game is in front");

        show(gallery, SW_SHOWMINNOACTIVE);
        assert!(!after(&mut test, 0.5).1, "nobody sees the gallery");
        show(gallery, SW_SHOWNOACTIVATE);
        assert_eq!(after(&mut test, 0.01), (true, true), "it covers the game");
        for window in [gallery, game] {
            unsafe { DestroyWindow(window) };
        }
    });
    checks.join().unwrap();
}

/// How many pictures of the GIF follow each other within a second, which passes at once.
fn pictures_in_a_second(test: &mut Test) -> usize {
    /* Rune wakes up for each of them. */
    let mut due = test.rt.wake_deadline();
    let steps = (0..100).filter(|_| {
        test.rt.frame_after_gap(0.01);
        let last = std::mem::replace(&mut due, test.rt.wake_deadline());
        last.zip(due).is_some_and(|(last, due)| due > last + 0.01)
    });
    steps.count()
}

#[test]
fn a_gif_stands_still_while_the_gallery_is_hidden() {
    let mut test = with_files("m", "gif", &[gif()]);
    let start = Instant::now();
    while test.rt.wake_deadline().is_none() {
        assert!(start.elapsed() < Duration::from_secs(8), "it never moves");
        std::thread::sleep(Duration::from_millis(2));
        test.frames();
    }
    let pictures = [false, true, false].map(|hidden| {
        test.rt.update(move |s, tx| {
            s.set_hidden(hidden, tx);
        });
        test.rt.frame_after_gap(0.0);
        pictures_in_a_second(&mut test)
    });
    assert_eq!(pictures, [10, 0, 10], "two take 80 and 120 milliseconds");
}

#[test]
fn a_recorded_loop_stands_still_while_the_gallery_is_hidden() {
    let Some(video) = video() else { return };
    let mut test = with_files("m", "mp4", &[video]);
    let file = images(&test, "m").remove(0);
    let picture = test.s().portraits.picture(&file, PictureSize::Card, 1.0);
    let Some(Picture::Loop(player)) = picture else {
        panic!("the loop is not there");
    };
    let start = Instant::now();
    while player.state() == PlayerState::Loading {
        assert!(start.elapsed() < Duration::from_secs(8), "it never loads");
        std::thread::sleep(Duration::from_millis(2));
    }
    let plays = [false, true, false].map(|hidden| {
        test.rt.update(move |s, tx| {
            s.set_hidden(hidden, tx);
        });
        test.frames();
        player.is_playing()
    });
    assert_eq!(plays, [true, false, true], "{:?}", player.state());
}

#[test]
fn recorded_loops_play_and_other_pictures_do_not() {
    let test = Test::open(&court());
    let picture = |name: &str| {
        let path = test.s().data_dir.join(name);
        test.s()
            .portraits
            .picture(&path, PictureSize::Card, 1.0)
            .unwrap()
    };
    assert!(matches!(picture("new.mp4"), Picture::Loop(_)));
    assert!(matches!(picture("old.webm"), Picture::Loop(_)));
    assert!(matches!(picture("still.png"), Picture::Still(_)));
}
