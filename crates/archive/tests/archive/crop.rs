use archive::{Crop, PORTRAIT_SIZE, crop_still};

fn picture(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect()
}

fn pixels(portrait: &[u8]) -> impl Iterator<Item = &[u8; 4]> {
    assert_eq!(portrait.len(), PORTRAIT_SIZE * PORTRAIT_SIZE * 4);
    portrait.as_chunks().0.iter()
}

#[test]
fn the_portrait_shows_exactly_the_chosen_square() {
    let blue = [0, 0, 255, 255];
    let source = picture(800, 600, |x, y| {
        if (300..500).contains(&x) && (100..300).contains(&y) {
            blue
        } else {
            [255, 0, 0, 255]
        }
    });
    let crop = Crop {
        x: 299.6,
        y: 100.4,
        size: 200.3,
    };
    let portrait = crop_still(&source, 800, 600, crop).unwrap();
    assert!(
        pixels(&portrait).all(|pixel| *pixel == blue),
        "Nothing around it shines through."
    );
}

#[test]
fn a_square_of_the_right_size_stays_as_it_is() {
    let source = picture(500, 460, |x, y| [x as u8, y as u8, (x * y) as u8, 255]);
    let portrait = crop_still(
        &source,
        500,
        460,
        Crop {
            x: 50.0,
            y: 10.0,
            size: 450.0,
        },
    )
    .unwrap();
    let expected = picture(450, 450, |x, y| {
        let (x, y) = (x + 50, y + 10);
        [x as u8, y as u8, (x * y) as u8, 255]
    });
    assert!(portrait == expected);
}

#[test]
fn a_smaller_portrait_is_made_from_all_pixels() {
    let source = picture(1800, 1800, |x, y| {
        if (x + y) % 2 == 0 {
            [255; 4]
        } else {
            [0, 0, 0, 255]
        }
    });
    let portrait = crop_still(
        &source,
        1800,
        1800,
        Crop {
            x: 0.0,
            y: 0.0,
            size: 1800.0,
        },
    )
    .unwrap();
    assert!(pixels(&portrait).all(|pixel| {
        pixel[..3]
            .iter()
            .all(|channel| (125..=130).contains(channel))
    }));
}

#[test]
fn transparent_edges_do_not_turn_dark() {
    for size in [100, 1000] {
        let source = picture(size, size, |x, y| {
            let distance = (x as f64 / size as f64 - 0.5).hypot(y as f64 / size as f64 - 0.5);
            if distance < 0.4 {
                [250, 240, 230, 255]
            } else {
                [0; 4]
            }
        });
        let crop = Crop {
            x: 0.0,
            y: 0.0,
            size: size.into(),
        };
        let portrait = crop_still(&source, size, size, crop).unwrap();
        assert!(pixels(&portrait).any(|pixel| pixel[3] == 0));
        assert!(pixels(&portrait).any(|pixel| (1..255).contains(&pixel[3])));
        for pixel in pixels(&portrait).filter(|pixel| pixel[3] > 0) {
            assert_eq!(pixel[..3], [250, 240, 230], "with alpha {}", pixel[3]);
        }
    }
}

#[test]
fn a_square_outside_of_the_picture_is_moved_into_it() {
    let source = picture(100, 50, |x, y| {
        if x < 50 && y < 50 {
            [255; 4]
        } else {
            [0, 0, 0, 255]
        }
    });
    let white = |crop| {
        let portrait = crop_still(&source, 100, 50, crop).unwrap();
        pixels(&portrait).filter(|pixel| pixel[0] == 255).count()
    };
    assert_eq!(
        white(Crop {
            x: -20.0,
            y: -1.0,
            size: 9999.0
        }),
        PORTRAIT_SIZE * PORTRAIT_SIZE
    );
    assert_eq!(
        white(Crop {
            x: 9999.0,
            y: 9999.0,
            size: 10.0
        }),
        0
    );
    assert_eq!(
        white(Crop {
            x: f64::NAN,
            y: f64::NAN,
            size: f64::NAN
        }),
        PORTRAIT_SIZE * PORTRAIT_SIZE
    );
}

#[test]
fn a_picture_without_pixels_is_an_error() {
    let crop = Crop {
        x: 0.0,
        y: 0.0,
        size: 1.0,
    };
    for (rgba, width, height) in [(&[][..], 0, 0), (&[0; 4][..], 0, 1), (&[0; 7][..], 2, 1)] {
        assert_eq!(
            crop_still(rgba, width, height, crop).unwrap_err(),
            "The clipboard image could not be decoded."
        );
    }
}
