use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use made_up_sequences::{
    CameraTurn, FileType, Glow, Lens, LightOnLand, ListedNight, MadeUpSequence, MovingGlow,
    PaintedLand, Projection, Random, Rotation, Star, View,
};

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
        // one colour: the stars here are white.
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

/// What the camera wrote down, as a photo tool shows it.
fn written(file: &Path, tag: exif::Tag) -> Option<String> {
    let mut reader = BufReader::new(File::open(file).unwrap());
    let details = exif::Reader::new()
        .read_from_container(&mut reader)
        .unwrap();
    let field = details.get_field(tag, exif::In::PRIMARY)?;
    Some(field.display_value().to_string().replace('"', ""))
}

/// `DateTimeOriginal` and `SubSecTimeOriginal`.
fn capture_time(file: &Path) -> (String, String) {
    (
        written(file, exif::Tag::DateTimeOriginal).unwrap(),
        written(file, exif::Tag::SubSecTimeOriginal).unwrap(),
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
                // one colour: the stars here are white.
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

#[test]
fn painted_land_has_soft_borders_masts_that_taper_and_rough_patches() {
    const LAND: [f64; 3] = [0.1; 3];
    let new = || PaintedLand::new(400, 100);
    let hidden =
        |land: &PaintedLand, row: usize| -> f32 { land.hides()[row * 400..][..400].iter().sum() };

    let mut soft = new();
    soft.paint(LAND, 20.0, |x, _| x - 200.0);
    let at = |x: usize| soft.hides()[50 * 400 + x];
    assert_eq!([at(180), at(200), at(220)], [1.0, 0.5, 0.0]);
    assert!((at(195) - 0.75).abs() < 1e-6, "it is {}", at(195));

    let mut mast = new();
    mast.stick(LAND, (200.0, 99.0), (200.0, 0.0), (20.0, 2.0));
    let widths = [90, 10].map(|row| hidden(&mast, row));
    assert!(
        (widths[0] - 18.4).abs() < 0.5 && (widths[1] - 3.8).abs() < 0.5,
        "{widths:?}"
    );

    let light_of = |by: f64| {
        let mut land = new();
        land.paint(LAND, 1.0, |_, _| -9.0);
        land.roughen(by, 10.0, &mut Random::new(1));
        let night = MadeUpSequence {
            width: 400,
            height: 100,
            stars: Vec::new(),
            painted_land: Some(land),
            ..quarter_turn()
        };
        let light = night.light(0);
        // one colour: the land is grey.
        let off = light.iter().map(|light| (light[0] / LAND[0]).ln().powi(2));
        (off.sum::<f64>() / light.len() as f64).sqrt()
    };
    assert!(light_of(0.0) < 1e-6);
    let spread = light_of(0.2);
    assert!(
        (0.1..0.2).contains(&spread),
        "smooth patches spread a little less: {spread}"
    );
}

/// The land is half as bright as the sky: a hill from row 200 on, a leaning mast on it, and a window in the hill.
#[test]
fn painted_land_hides_the_sky_except_in_its_windows() {
    const LAND: [f64; 3] = [0.1, 0.05, 0.025];
    let mut night = MadeUpSequence {
        width: 320,
        height: 300,
        stars: Vec::new(),
        sky: [0.2, 0.1, 0.05],
        ..quarter_turn()
    };
    let (width, height) = (night.width, night.height);
    let mut painted_land = PaintedLand::new(width, height);
    painted_land.paint(LAND, 1.0, |_, y| 200.0 - y);
    painted_land.stick(LAND, (100.0, 205.0), (140.0, 100.0), (6.0, 6.0));
    // The borders are at 200 and, at the round tip of the mast, at 97. There, just half of the sky is hidden.
    assert_eq!([50.0, 140.0].map(|x| painted_land.top_at(x)), [201.0, 98.0]);
    painted_land.cut(|x, y| (x - 280.0).hypot(y - 240.0) - 10.0);
    // A torch lights up its left side in the second frame, and a lamp its right side in both.
    painted_land.lights.push(LightOnLand {
        frames: vec![1],
        place: (20.0, 240.0),
        reach: 10.0,
        light: LAND,
    });
    painted_land.light_up((200.0, 240.0), 10.0, LAND);
    night.painted_land = Some(painted_land);

    let places = [
        ("sky", (50, 150), [2.0, 2.0]),
        ("beside the mast", (110, 150), [2.0, 2.0]),
        ("mast", (120, 152), [1.0, 1.0]),
        ("window", (280, 240), [2.0, 2.0]),
        ("hill", (250, 280), [1.0, 1.0]),
        ("torch", (20, 240), [1.0, 2.0]),
        ("lamp", (200, 240), [2.0, 2.0]),
    ];
    for (what, (x, y), times) in places {
        let light = [0, 1].map(|frame| night.light(frame)[(y * width + x) as usize]);
        for (light, times) in light.iter().zip(times) {
            let is_right = |colour: usize| (light[colour] / LAND[colour] - times).abs() < 1e-4;
            assert!(
                (0..3).all(is_right),
                "{what} is {light:?}, not {times} times {LAND:?}"
            );
        }
    }
}

#[test]
fn a_glow_can_move_and_change() {
    let night = MadeUpSequence {
        stars: Vec::new(),
        sky: [0.0; 3],
        frames: 3,
        moving_glows: vec![MovingGlow {
            glow: Glow {
                place: (20.0, 30.0),
                reach: (10.0, 10.0),
                light: [0.4, 0.2, 0.1],
                turns: false,
            },
            step: (80.0, 40.0),
            strengths: vec![1.0, 0.5],
        }],
        ..quarter_turn()
    };
    let light = |frame: u32, x: u32, y: u32| night.light(frame)[(y * night.width + x) as usize];
    assert_eq!(light(0, 20, 30), [0.4, 0.2, 0.1]);
    assert_eq!(light(1, 100, 70), [0.2, 0.1, 0.05]);
    let left = light(1, 20, 30);
    assert!(left.iter().all(|light| *light < 1e-6), "it has moved on");
    assert_eq!(light(2, 100, 70), [0.0; 3], "it is gone");
}

#[test]
fn a_mistake_in_a_list_is_explained() {
    let lists = [
        ("", "the list is empty"),
        ("exposure\n", "the list has no photos"),
        (
            "exposure, exposure\n30, 20",
            "the column exposure is there twice",
        ),
        (
            "exposure, time\n30, 2",
            "there is no column called \"time\", only ",
        ),
        (
            "# a night\ncount, exposure\n\n3, 30\n3, long",
            "line 5: \"long\" isn't a number for exposure",
        ),
        ("count, exposure\n3", "line 2: it has no exposure"),
        (
            "count, exposure\n0, 30",
            "line 2: it needs at least one photo",
        ),
        (
            "exposure\ninf",
            "line 2: \"inf\" isn't a number for exposure",
        ),
        (
            "exposure\n0.0004",
            "line 2: the exposure has to be at least 0.001 seconds",
        ),
        (
            "exposure, aperture\n30, 0",
            "line 2: the aperture and the ISO have to be more than 0",
        ),
        (
            "exposure\n30, 2",
            "line 2: it has more numbers than the list has columns",
        ),
    ];
    for (list, expected) in lists {
        let said = ListedNight::read(list).unwrap_err();
        assert!(said.starts_with(expected), "{list:?}: {said}");
    }
}

#[test]
fn a_list_gives_each_photo_its_time_and_settings() {
    let folder = tempfile::tempdir().unwrap();
    // The second photo starts 30 + 2 seconds after the first, the third 20 seconds later than usual, and two are missing
    // before the last.
    let list = "iso, exposure, count, pause, missing\n1600, 30, 2\n800, 10, 1, 20\n, 10, 1, , 2";
    let look = MadeUpSequence {
        width: 48,
        height: 32,
        ..Default::default()
    };
    let night = ListedNight::read(list).unwrap();

    let files = night.write(folder.path(), look, FileType::Tiff16).unwrap();

    let names: Vec<_> = files.iter().map(|file| file.file_name().unwrap()).collect();
    assert_eq!(
        names,
        [
            "DSC_0001.tif",
            "DSC_0002.tif",
            "DSC_0003.tif",
            "DSC_0006.tif"
        ]
    );
    let times: Vec<_> = files.iter().map(|file| capture_time(file).0).collect();
    let expected = ["20:00:00", "20:00:32", "20:01:24", "20:02:00"];
    assert_eq!(times, expected.map(|time| format!("2024-01-10 {time}")));
    let settings = |file: &PathBuf| {
        let tags = [
            exif::Tag::ExposureTime,
            exif::Tag::PhotographicSensitivity,
            exif::Tag::FNumber,
        ];
        tags.map(|tag| written(file, tag))
    };
    let of = |exposure: &str, iso: Option<&str>| {
        [Some(exposure), iso, None].map(|text| text.map(str::to_owned))
    };
    let expected = [
        of("30", Some("1600")),
        of("30", Some("1600")),
        of("10", Some("800")),
        of("10", None),
    ];
    assert_eq!(files.iter().map(settings).collect::<Vec<_>>(), expected);
}

#[test]
fn a_camera_that_turns_moves_the_stars_and_the_land_alike() {
    // A lens that looks at the middle of the picture. If the camera turns by an angle, what is there moves by the focal
    // length times the angle's tangent.
    let lens = Lens {
        projection: Projection::Rectilinear,
        focal_length: 300.0,
        centre: (100.0, 60.0),
        distortion: [0.0; 2],
    };
    let mut land = PaintedLand::new(201, 121);
    land.paint([0.3, 0.2, 0.1], 1.0, |x, y| (100.0 - x).max(80.0 - y)); // from the middle to the right, below row 80
    let degrees = (8.0_f64 / 300.0).atan().to_degrees();
    let night = MadeUpSequence {
        width: 201,
        height: 121,
        view: Some(View {
            north_pole: [0.0, 0.0, 1.0],
            lens,
        }),
        // Right at the pole, so that it stands still.
        stars: vec![Star {
            distance: 0.0,
            angle: 0.0,
            colour: [0.8; 3],
        }],
        sky: [0.0; 3],
        painted_land: Some(land),
        // It turns evenly, half of the way in frame 2 and all of it from frame 3 on.
        camera_turns: vec![CameraTurn {
            between: [1, 3],
            rotation: Rotation {
                axis: [0.0, 1.0, 0.0],
                degrees,
            },
        }],
        frames: 5,
        ..Default::default()
    };

    for (frame, moved) in [(0, 0.0), (1, 0.0), (2, 4.0), (3, 8.0), (4, 8.0)] {
        let light = night.light(frame);
        let row = |y: usize| &light[y * 201..][..201];
        // one colour: the star is white, and only its place matters
        let brightest = (0..201).max_by(|&a, &b| row(60)[a][1].total_cmp(&row(60)[b][1]));
        assert_eq!(brightest, Some(100 + moved as usize), "frame {frame}");
        // Where the land is half as bright as further inside, its edge is.
        // one colour: all three have the same edge
        let edge = (0..201).find(|&x| row(110)[x][0] > 0.15).unwrap() as f64;
        assert!(
            (edge - 100.0 - moved).abs() <= 1.0,
            "frame {frame}: the land starts at {edge}"
        );
        let (x, y) = night.seen_at((100.0, 60.0), frame);
        assert!((x - 100.0 - moved).abs() < 0.01 && (y - 60.0).abs() < 1e-9);
    }
}
