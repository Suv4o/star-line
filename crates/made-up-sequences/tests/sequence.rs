use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use made_up_sequences::{FileType, Lens, MadeUpSequence, Projection, Rotation, Star, View};

/// Two frames, a quarter of a sidereal day (21,541 s) apart, with one star 40 px right of the pole.
fn quarter_turn() -> MadeUpSequence {
    MadeUpSequence {
        width: 121,
        height: 111,
        pole: (60.0, 50.0),
        stars: vec![Star {
            distance: 40.0,
            angle: 0.0,
            colour: [0.8, 0.8, 0.8],
        }],
        sky: [0.0; 3],
        frames: 2,
        exposure_seconds: 10.0,
        dead_seconds: 21_531.0,
        ..Default::default()
    }
}

fn brightest_point(file: &Path) -> (u32, u32) {
    let picture = image::open(file).unwrap().into_rgb16();
    let (x, y, _) = picture
        .enumerate_pixels()
        .max_by_key(|(_, _, pixel)| pixel[1])
        .unwrap();
    (x, y)
}

#[test]
fn stars_turn_anticlockwise_around_the_pole_once_per_sidereal_day() {
    let folder = tempfile::tempdir().unwrap();

    let files = quarter_turn()
        .write(folder.path(), FileType::Tiff16)
        .unwrap();

    assert_eq!(brightest_point(&files[0]), (100, 50));
    assert_eq!(brightest_point(&files[1]), (60, 10));
}

/// `DateTimeOriginal` and `SubSecTimeOriginal`, as a photo tool shows them.
fn capture_time(file: &Path) -> (String, String) {
    let mut reader = BufReader::new(File::open(file).unwrap());
    let details = exif::Reader::new()
        .read_from_container(&mut reader)
        .unwrap();
    let text = |tag| {
        let field = details.get_field(tag, exif::In::PRIMARY).unwrap();
        field.display_value().to_string().replace('"', "")
    };
    (
        text(exif::Tag::DateTimeOriginal),
        text(exif::Tag::SubSecTimeOriginal),
    )
}

#[test]
fn every_kind_of_file_carries_its_capture_time() {
    let sequence = MadeUpSequence {
        dead_seconds: 21_531.25,
        ..quarter_turn()
    };

    for file_type in [FileType::Tiff8, FileType::Tiff16, FileType::Jpeg] {
        let folder = tempfile::tempdir().unwrap();
        let files = sequence.write(folder.path(), file_type).unwrap();

        let times: Vec<_> = files.iter().map(|file| capture_time(file)).collect();
        assert_eq!(
            times,
            [
                ("2024-01-10 20:00:00".into(), "000".into()),
                ("2024-01-11 01:59:01".into(), "250".into()),
            ],
            "{file_type:?}"
        );
        assert_eq!(brightest_point(&files[0]), (100, 50), "{file_type:?}");
    }
}

/// Where a star is at the start and a quarter of a sidereal day later, for a camera with a lens of 100 px that
/// looks at the point (200, 150). The star is `distance` degrees from the northern pole, to the right.
fn seen_with(projection: Projection, north_pole: [f64; 3], distance: f64) -> [(f64, f64); 2] {
    let lens = Lens {
        projection,
        focal_length: 100.0,
        centre: (200.0, 150.0),
        distortion: [0.0; 2],
    };
    let night = MadeUpSequence {
        view: Some(View { north_pole, lens }),
        ..Default::default()
    };
    let star = Star {
        distance,
        angle: 0.0,
        colour: [1.0; 3],
    };
    [0.0, 21_541.022_6].map(|seconds| night.star_position(&star, seconds))
}

#[track_caller]
fn assert_close(seen: [(f64, f64); 2], expected: [(f64, f64); 2]) {
    for (seen, expected) in seen.iter().zip(expected) {
        let distance = (seen.0 - expected.0).hypot(seen.1 - expected.1);
        assert!(distance < 0.01, "{seen:?} instead of {expected:?}");
    }
}

#[test]
fn every_kind_of_lens_puts_stars_where_its_formula_says() {
    let ahead = [0.0, 0.0, 1.0];
    // 100 px times tan 45°, 2 tan 45°, 90° in radians, and 2 sin 45°. A quarter of a day later the star is above
    // the pole.
    for (projection, distance, radius) in [
        (Projection::Rectilinear, 45.0, 100.0),
        (Projection::Stereographic, 90.0, 200.0),
        (Projection::Equidistant, 90.0, 157.08),
        (Projection::Equisolid, 90.0, 141.42),
    ] {
        let seen = seen_with(projection, ahead, distance);
        assert_close(seen, [(200.0 + radius, 150.0), (200.0, 150.0 - radius)]);
    }
}

#[test]
fn the_southern_sky_turns_clockwise() {
    // The northern pole is right behind the camera, so 135° from it is 45° from the southern one.
    let seen = seen_with(Projection::Rectilinear, [0.0, 0.0, -1.0], 135.0);

    assert_close(seen, [(300.0, 150.0), (200.0, 250.0)]);
}

#[test]
fn a_star_behind_the_camera_is_nowhere_in_the_picture() {
    let [(x, y), _] = seen_with(Projection::Rectilinear, [0.0, 0.0, 1.0], 120.0);

    assert!(x.is_infinite() && y.is_infinite(), "{x}, {y}");
}

#[test]
fn a_camera_can_be_turned_sink_and_stand_in_the_wind() {
    // One star 40 px to the right of the middle. The pole is there too, so the sky doesn't move it.
    let night = MadeUpSequence {
        view: Some(View {
            north_pole: [0.4, 0.0, 1.0],
            lens: Lens {
                projection: Projection::Rectilinear,
                focal_length: 100.0,
                centre: (60.0, 50.0),
                distortion: [0.0, 0.0],
            },
        }),
        stars: vec![Star {
            distance: 0.0,
            ..quarter_turn().stars[0].clone()
        }],
        ..quarter_turn()
    };
    let places = |night: &MadeUpSequence| {
        let folder = tempfile::tempdir().unwrap();
        let files = night.write(folder.path(), FileType::Tiff16).unwrap();
        [&files[0], &files[1]].map(|file| brightest_point(file))
    };
    assert_eq!(places(&night), [(100, 50), (100, 50)]);
    let turned = MadeUpSequence {
        rotated: Some((
            1,
            Rotation {
                axis: [0.0, 0.0, 1.0],
                degrees: 90.0,
            },
        )),
        ..night.clone()
    };
    assert_eq!(places(&turned), [(100, 50), (60, 90)]);
    let sinking = MadeUpSequence {
        drift: (-3.0, 5.0),
        ..night.clone()
    };
    assert_eq!(places(&sinking), [(100, 50), (97, 55)]);
    let windy = MadeUpSequence { wind: 8.0, ..night };
    let [first, second] = places(&windy);
    assert_ne!(first, second);
}

#[test]
fn wind_moves_all_stars_together_and_scatter_each_on_its_own() {
    // The second star is 20 px above the first.
    let two_stars = MadeUpSequence {
        stars: [(20.0, 0.0), (20.0 * 2f64.sqrt(), 45.0)]
            .map(|(distance, angle)| Star {
                distance,
                angle,
                colour: [0.8, 0.8, 0.8],
            })
            .to_vec(),
        dead_seconds: 0.0,
        ..quarter_turn()
    };
    // How far apart they are in the first frame.
    let apart = |night: &MadeUpSequence| {
        let folder = tempfile::tempdir().unwrap();
        let files = night.write(folder.path(), FileType::Tiff16).unwrap();
        let mut picture = image::open(&files[0]).unwrap().into_rgb16();
        let mut brightest = || {
            let (x, y, _) = (picture.enumerate_pixels())
                .max_by_key(|(_, _, pixel)| pixel[1])
                .unwrap();
            for (_, _, pixel) in (picture.enumerate_pixels_mut())
                .filter(|(i, j, _)| i.abs_diff(x) < 6 && j.abs_diff(y) < 6)
            {
                pixel.0 = [0; 3];
            }
            (i64::from(x), i64::from(y))
        };
        let (one, other) = (brightest(), brightest());
        ((one.0 - other.0).abs(), (one.1 - other.1).abs())
    };
    assert_eq!(apart(&two_stars), (0, 20));
    let windy = MadeUpSequence {
        wind: 4.0,
        ..two_stars.clone()
    };
    let (right, down) = apart(&windy);
    assert!(right <= 1 && (19..=21).contains(&down), "{right}, {down}");
    let scattered = MadeUpSequence {
        scatter: 4.0,
        ..two_stars
    };
    let (right, down) = apart(&scattered);
    assert!(right > 1 || !(19..=21).contains(&down), "{right}, {down}");
}

#[test]
fn glitter_is_somewhere_else_in_each_frame() {
    let glittering = MadeUpSequence {
        stars: Vec::new(),
        glitter: Some((1..3, 1)),
        frames: 4,
        ..quarter_turn()
    };
    let folder = tempfile::tempdir().unwrap();
    let files = glittering.write(folder.path(), FileType::Tiff16).unwrap();
    let is_dark = |file| (image::open(file).unwrap().into_rgb16().pixels()).all(|p| p.0 == [0; 3]);
    assert_eq!(
        [0, 1, 2, 3].map(|frame: usize| is_dark(&files[frame])),
        [true, false, false, true]
    );
    assert_ne!(brightest_point(&files[1]), brightest_point(&files[2]));
}
