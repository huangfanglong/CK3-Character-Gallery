use std::fs::{self, File};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use archive::{CaptureFrame, DockPosition, DockPreferences, LiveLink, Settings};
use serde_json::json;

use crate::{TestFolder, names_in, read_json};

/// The files that Chromium wrote for a gallery of version 4, once before and once after it
/// moved the log into a table.
const LOG: &[u8] = include_bytes!("fixtures/profile-log.bin");
const TABLE: &[u8] = include_bytes!("fixtures/profile-table.bin");
const LOG_AFTER_TABLE: &[u8] = include_bytes!("fixtures/profile-table-log.bin");

/// Opens a file like a program that lets no other one use it.
fn hold(path: &Path) -> File {
    File::options().read(true).share_mode(0).open(path).unwrap()
}

fn old_profile(folder: &Path, files: &[(&str, &[u8])]) -> PathBuf {
    let profile = folder.join("ck3-character-gallery");
    let database = profile.join("Local Storage").join("leveldb");
    fs::create_dir_all(&database).unwrap();
    for (name, content) in files {
        fs::write(database.join(name), content).unwrap();
    }
    profile
}

fn sample_settings() -> Settings {
    Settings {
        favorites: vec!["b2".into(), "a1".into(), "c3".into()],
        living_contact: true,
        capture_frames: [(
            (1920, 1080),
            CaptureFrame {
                center_x: 0.5,
                center_y: 0.4,
                size: 0.75,
            },
        )]
        .into(),
        whole_window_frames: Default::default(),
        loop_search_seconds: 7,
    }
}

/// The same as version 4 stored them. Its frames belong to pictures of the whole window.
fn settings_of_version_4() -> Settings {
    let settings = sample_settings();
    Settings {
        capture_frames: Default::default(),
        whole_window_frames: settings.capture_frames,
        ..settings
    }
}

#[test]
fn settings_survive_a_restart() {
    let folder = TestFolder::new();
    assert_eq!(Settings::load(&folder, None).unwrap(), Settings::default());
    assert_eq!(Settings::default().loop_search_seconds, 2);
    assert!(names_in(&folder).is_empty(), "Defaults need no file.");

    let settings = sample_settings();
    settings.save(&folder).unwrap();
    assert_eq!(names_in(&folder), ["gallery-settings.json"]);
    assert_eq!(
        read_json(&folder.join("gallery-settings.json")),
        json!({
            "favorites": ["b2", "a1", "c3"],
            "livingContact": true,
            "captureFrames": { "1920x1080": { "centerX": 0.5, "centerY": 0.4, "size": 0.75 } },
            "loopSearchSeconds": 7,
        })
    );
    assert_eq!(Settings::load(&folder, None).unwrap(), settings);
}

/// New frames join those of version 4, also for a picture of the same size.
#[test]
fn both_kinds_of_portrait_frames_are_kept_apart() {
    let folder = TestFolder::new();
    let frame = |size| CaptureFrame {
        center_x: 0.5,
        center_y: 0.5,
        size,
    };
    let settings = Settings {
        capture_frames: [((1920, 1080), frame(0.25)), ((1600, 900), frame(0.5))].into(),
        ..settings_of_version_4()
    };
    settings.save(&folder).unwrap();
    let saved = read_json(&folder.join("gallery-settings.json"));
    assert_eq!(saved["captureFrames"]["1920x1080"]["size"], 0.25);
    assert_eq!(saved["wholeWindowFrames"]["1920x1080"]["size"], 0.75);
    assert_eq!(Settings::load(&folder, None).unwrap(), settings);
}

#[test]
fn unusable_settings_are_replaced_one_by_one() {
    let folder = TestFolder::new();
    let file = folder.join("gallery-settings.json");
    for damaged in ["{ \"favorites\": ", "null", "[]", "7", ""] {
        fs::write(&file, damaged).unwrap();
        assert_eq!(
            Settings::load(&folder, None).unwrap(),
            Settings::default(),
            "{damaged}"
        );
    }
    let odd = json!({
        "favorites": ["a", 5, "b", "a", null],
        "livingContact": "yes",
        "captureFrames": {
            "1920x1080": { "centerX": 0.5, "centerY": 1, "size": 1 },
            "800x600": { "centerX": 1.5, "centerY": 0.5, "size": 0.5 },
            "640x480": { "centerX": 0.5, "centerY": 0.5, "size": 0 },
            "wide": { "centerX": 0.5, "centerY": 0.5, "size": 0.5 },
        },
        "loopSearchSeconds": 99,
    });
    fs::write(&file, odd.to_string()).unwrap();
    assert_eq!(
        Settings::load(&folder, None).unwrap(),
        Settings {
            favorites: vec!["a".into(), "b".into()],
            living_contact: false,
            capture_frames: [(
                (1920, 1080),
                CaptureFrame {
                    center_x: 0.5,
                    center_y: 1.0,
                    size: 1.0
                }
            )]
            .into(),
            whole_window_frames: Default::default(),
            loop_search_seconds: 25,
        }
    );
    for (seconds, expected) in [
        (json!(0), 2),
        (json!(-3), 2),
        (json!("7"), 2),
        (json!(3.9), 3),
    ] {
        fs::write(&file, json!({ "loopSearchSeconds": seconds }).to_string()).unwrap();
        assert_eq!(
            Settings::load(&folder, None).unwrap().loop_search_seconds,
            expected
        );
    }
}

#[test]
fn settings_in_use_are_no_defaults() {
    let folder = TestFolder::new();
    let settings = sample_settings();
    settings.save(&folder).unwrap();
    let dock = DockPreferences {
        enabled: false,
        ..DockPreferences::default()
    };
    dock.save(&folder).unwrap();

    let held = (
        hold(&folder.join("gallery-settings.json")),
        hold(&folder.join("ui-settings.json")),
    );
    assert_eq!(
        Settings::load(&folder, None).unwrap_err(),
        "Nothing was saved, because another program is using your gallery settings. Try again in a moment."
    );
    assert_eq!(
        DockPreferences::load(&folder).unwrap_err(),
        "Nothing was saved, because another program is using your dock settings. Try again in a moment."
    );
    assert!(dock.save(&folder).is_err());
    drop(held);
    assert_eq!(Settings::load(&folder, None).unwrap(), settings);
    assert_eq!(DockPreferences::load(&folder).unwrap(), dock);
    assert_eq!(
        names_in(&folder),
        ["gallery-settings.json", "ui-settings.json"]
    );
}

#[test]
fn settings_of_version_4_are_taken_over_once() {
    let folder = TestFolder::new();
    let data_dir = folder.join("data");
    let profile = old_profile(
        &folder,
        &[("000003.log", LOG), ("LOCK", b""), ("LOG", b"text")],
    );
    let database = profile.join("Local Storage").join("leveldb");
    let settings = Settings::load(&data_dir, Some(&profile)).unwrap();
    assert_eq!(settings, settings_of_version_4());
    assert_eq!(names_in(&database), ["000003.log", "LOCK", "LOG"]);
    assert_eq!(
        fs::read(database.join("000003.log")).unwrap(),
        LOG,
        "The profile is only read."
    );

    // A damaged file is no reason to forget them.
    fs::write(data_dir.join("gallery-settings.json"), "{ \"favorites\": ").unwrap();
    assert_eq!(Settings::load(&data_dir, Some(&profile)).unwrap(), settings);

    fs::write(database.join("000003.log"), "changed").unwrap();
    assert_eq!(Settings::load(&data_dir, Some(&profile)).unwrap(), settings);
}

#[test]
fn the_newest_values_of_version_4_count() {
    let folder = TestFolder::new();
    let load = |name: &str, files: &[(&str, &[u8])]| {
        let profile = old_profile(&folder.join(name), files);
        Settings::load(&folder.join(name), Some(&profile)).unwrap()
    };
    assert_eq!(
        load("table", &[("000003.ldb", TABLE)]),
        settings_of_version_4()
    );
    // The log changes the favorites and the living contact sheet, and deletes the seconds.
    let expected = Settings {
        favorites: vec!["c3".into(), "é-你好".into(), "a1".into()],
        living_contact: false,
        loop_search_seconds: 2,
        ..settings_of_version_4()
    };
    assert_eq!(
        load(
            "both",
            &[("000003.ldb", TABLE), ("000004.log", LOG_AFTER_TABLE)]
        ),
        expected
    );
    assert_eq!(
        load(
            "renamed",
            &[("000009.ldb", TABLE), ("000001.log", LOG_AFTER_TABLE)]
        ),
        expected
    );
}

#[test]
fn an_unusable_old_profile_means_defaults() {
    let folder = TestFolder::new();
    let data_dir = folder.join("data");
    let load = |profile: &Path| Settings::load(&data_dir, Some(profile)).unwrap();
    assert_eq!(load(&folder.join("missing")), Settings::default());
    assert_eq!(load(&old_profile(&folder, &[])), Settings::default());
    assert!(!data_dir.exists());

    // Windows never lets anyone read a folder like a file, so waiting for that would not help.
    let profile = old_profile(&folder, &[("000003.log", LOG)]);
    let database = profile.join("Local Storage").join("leveldb");
    fs::create_dir(database.join("000004.log")).unwrap();
    assert_eq!(load(&profile), settings_of_version_4());
}

/// Otherwise the first change would save the defaults, and the old settings would never be read
/// again.
#[test]
fn an_old_profile_in_use_is_waited_for() {
    let folder = TestFolder::new();
    let data_dir = folder.join("data");
    let files = [("000005.ldb", TABLE), ("000006.log", LOG_AFTER_TABLE)];
    let profile = old_profile(&folder, &files);
    for (name, _) in files {
        let held = hold(&profile.join("Local Storage").join("leveldb").join(name));
        let error = Settings::load(&data_dir, Some(&profile)).unwrap_err();
        assert!(error.contains("another program is using"), "{error}");
        assert!(!data_dir.exists(), "nothing is saved for {name}");
        drop(held);
    }
    let settings = Settings::load(&data_dir, Some(&profile)).unwrap();
    assert_eq!(settings.favorites.len(), 3);
}

#[test]
fn a_damaged_old_profile_is_no_problem() {
    let folder = TestFolder::new();
    for (name, content) in [("000003.log", LOG), ("000003.ldb", TABLE)] {
        for position in (0..content.len()).step_by(29) {
            let mut flipped = content.to_vec();
            flipped[position] ^= 0xff;
            for damaged in [&flipped, &content[..position]] {
                let profile = old_profile(&folder, &[(name, damaged)]);
                Settings::load(&folder, Some(&profile)).unwrap();
                let _ = fs::remove_file(folder.join("gallery-settings.json"));
            }
        }
        fs::remove_dir_all(folder.join("ck3-character-gallery")).unwrap();
    }
}

#[test]
fn the_dock_file_keeps_its_format() {
    let folder = TestFolder::new();
    let data_dir = folder.join("data");
    assert_eq!(
        DockPreferences::load(&data_dir).unwrap(),
        DockPreferences::default()
    );

    let preferences = DockPreferences {
        enabled: false,
        position: DockPosition::Right,
        collection: "Court".into(),
        live_link: LiveLink::On,
    };
    preferences.save(&data_dir).unwrap();
    assert_eq!(
        fs::read_to_string(data_dir.join("ui-settings.json")).unwrap(),
        r#"{
  "enabled": false,
  "position": "right",
  "collection": "Court",
  "liveLink": {
    "decision": "enabled",
    "enabled": true
  }
}"#
    );
    assert_eq!(DockPreferences::load(&data_dir).unwrap(), preferences);
    assert_eq!(names_in(&data_dir), ["ui-settings.json"]);
    for live_link in [LiveLink::Undecided, LiveLink::Declined, LiveLink::Off] {
        for position in [DockPosition::Left, DockPosition::Center] {
            let preferences = DockPreferences {
                position,
                live_link,
                ..preferences.clone()
            };
            preferences.save(&data_dir).unwrap();
            assert_eq!(DockPreferences::load(&data_dir).unwrap(), preferences);
        }
    }
}

#[test]
fn unusable_dock_settings_are_replaced() {
    let folder = TestFolder::new();
    let load = |content: &str| {
        fs::write(folder.join("ui-settings.json"), content).unwrap();
        DockPreferences::load(&folder).unwrap()
    };
    let default = DockPreferences::default();
    assert_eq!(
        (default.enabled, default.position),
        (true, DockPosition::Center)
    );
    for damaged in [
        "{ \"enabled\": ",
        "null",
        "",
        r#"{ "enabled": "no", "position": "top", "collection": 42, "liveLink": { "enabled": true } }"#,
    ] {
        assert_eq!(load(damaged), default, "{damaged}");
    }
    let declined =
        r#"{ "collection": "  Court  ", "liveLink": { "decision": "declined", "enabled": true } }"#;
    let declined = load(declined);
    assert_eq!(declined.collection, "Court");
    assert_eq!(
        declined.live_link,
        LiveLink::Declined,
        "Nobody agreed to Live Game Link."
    );
    let long = json!({ "collection": "c".repeat(121) }).to_string();
    assert_eq!(load(&long).collection, "c".repeat(120));
}
