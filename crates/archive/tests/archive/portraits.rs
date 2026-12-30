use std::fs;
use std::path::Path;

use archive::{copy_portrait, delete_image, resolve_image, save_loop, save_portrait};

use crate::{TestFolder, names_in};

#[test]
fn portraits_stay_in_the_folder_of_their_character() {
    let folder = TestFolder::new();
    let before = archive::now();
    let path = save_portrait(
        &folder,
        "517ee730-eba6-48c7-8542-3725dab9f37c",
        b"png",
        "png",
    )
    .unwrap();
    assert_eq!(
        path.parent(),
        Some(
            &*folder
                .join("images")
                .join("517ee730-eba6-48c7-8542-3725dab9f37c")
        )
    );
    let name: i64 = path.file_stem().unwrap().to_str().unwrap().parse().unwrap();
    assert!((before..=archive::now()).contains(&name));
    assert_eq!(fs::read(path).unwrap(), b"png");

    for invalid in [
        "",
        "..",
        "../outside",
        "nested/path",
        r"nested\path",
        "C:/outside",
        "Zoë",
    ] {
        for result in [
            save_portrait(&folder, invalid, b"png", "png"),
            save_loop(&folder, invalid, b"mp4"),
        ] {
            assert_eq!(result.unwrap_err(), "The selected character is invalid.");
        }
    }
    assert_eq!(names_in(&folder.join("images")).len(), 1);
}

#[test]
fn a_picture_file_is_copied_as_it_is() {
    let folder = TestFolder::new();
    let picture = folder.join("Portrait.JPEG");
    fs::write(&picture, b"picture").unwrap();
    let copy = copy_portrait(&folder, "a", &picture).unwrap();
    assert_eq!(copy.extension().unwrap(), "jpeg");
    assert_eq!(fs::read(copy).unwrap(), b"picture");

    // A name can end with a dot, but only in a path that Windows takes literally.
    let nameless = fs::canonicalize(&*folder).unwrap().join("portrait.");
    fs::write(&nameless, b"picture").unwrap();
    let copy = copy_portrait(&folder, "a", &nameless).unwrap();
    assert_eq!(copy.extension().unwrap(), "png");
    fs::remove_file(nameless).unwrap();

    let missing = folder.join("missing.png");
    let error = copy_portrait(&folder, "a", &missing).unwrap_err();
    assert!(error.contains("missing.png"), "{error}");
    assert_eq!(names_in(&folder.join("images").join("a")).len(), 2);
}

#[test]
fn a_portrait_never_overwrites_another() {
    let folder = TestFolder::new();
    let paths: Vec<_> = (0..50_u8)
        .map(|content| save_portrait(&folder, "a", &[content], "png").unwrap())
        .collect();
    for (content, path) in (0..50).zip(paths) {
        assert_eq!(fs::read(path).unwrap(), [content]);
    }
}

#[test]
fn a_loop_is_a_video_of_limited_size() {
    let folder = TestFolder::new();
    let path = save_loop(&folder, "a", b"video").unwrap();
    assert_eq!(path.extension().unwrap(), "mp4");
    assert_eq!(fs::read(path).unwrap(), b"video");
    assert_eq!(
        save_loop(&folder, "b", b"").unwrap_err(),
        "Captured video data is invalid."
    );
    let too_large = vec![0; 75 * 1024 * 1024 + 1];
    assert_eq!(
        save_loop(&folder, "b", &too_large).unwrap_err(),
        "Captured video exceeds the 75 MiB limit."
    );
    assert_eq!(names_in(&folder.join("images")), ["a"]);
}

#[test]
fn relative_images_belong_to_the_folder_around_the_data() {
    let data_dir = Path::new(r"C:\gallery\character_gallery_data");
    assert_eq!(
        resolve_image(data_dir, r"character_gallery_data\images\a\0.png"),
        data_dir.join(r"images\a\0.png")
    );
    assert_eq!(
        resolve_image(data_dir, r"D:\pictures\a.png"),
        Path::new(r"D:\pictures\a.png")
    );
}

#[test]
fn only_images_of_the_archive_can_be_deleted() {
    let folder = TestFolder::new();
    let data_dir = folder.join("Data");
    let portrait = save_portrait(&data_dir, "a", b"png", "png").unwrap();
    let outside = folder.join("outside.png");
    let sibling = data_dir.join("images-old").join("a.png");
    fs::create_dir(sibling.parent().unwrap()).unwrap();
    fs::write(&outside, "keep").unwrap();
    fs::write(&sibling, "keep").unwrap();
    for image in [
        outside.to_str().unwrap(),
        sibling.to_str().unwrap(),
        data_dir.join(r"images\..\..\outside.png").to_str().unwrap(),
        data_dir.join("images").to_str().unwrap(),
        "outside.png",
        "",
    ] {
        assert_eq!(
            delete_image(&data_dir, image).unwrap_err(),
            "Portrait path is outside the local archive.",
            "{image}"
        );
    }
    assert!(outside.exists() && sibling.exists() && portrait.exists());

    // A portrait that was copied from a read-only file is read-only as well.
    let mut permissions = fs::metadata(&portrait).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&portrait, permissions).unwrap();
    let other_case = portrait.to_str().unwrap().replace("Data", "dATA");
    delete_image(&data_dir, &other_case).unwrap();
    assert!(!portrait.exists());
    delete_image(&data_dir, portrait.to_str().unwrap()).unwrap();
    let portrait = save_portrait(&data_dir, "a", b"png", "png").unwrap();
    let name = portrait.file_name().unwrap().to_str().unwrap();
    delete_image(&data_dir, &format!("Data/images/a/{name}")).unwrap();
    assert!(!portrait.exists());
}
