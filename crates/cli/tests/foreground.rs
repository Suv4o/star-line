//! Checks the foreground: where it ends, how clean it is, and how it is joined to the sky.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use image::{ImageBuffer, Rgb};
use made_up_sequences::{
    Camera, Dusk, FileType, Foreground, Lamp, MadeUpSequence, Sea, Sensitivity, Star, Turned, Wall,
};
use serde_json::Value;

mod command;
mod srgb;

use srgb::to_light;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

/// Land with rocks that reach up between the stars.
const LAND: Foreground = Foreground {
    top: 180,
    light: [0.006, 0.005, 0.004],
    rocks: 60.0,
};

/// A sensor with as much noise as in a real night.
fn noisy() -> Camera {
    Camera {
        noise: 15.0,
        noise_of_light: 90_000.0,
        ..Default::default()
    }
}

/// What the command made of a night.
struct Stacked {
    picture: Picture,
    /// The same with the foreground tinted.
    skyline: Picture,
    report: Value,
    /// What it wrote for the photographer.
    said: String,
}

fn run(options: &[&str], photos: &Path, out: &Path) -> Output {
    let mut command = Command::new(command::path());
    command.args(["stack", "--on", "processor"]).args(options);
    command.arg(photos).arg("--out").arg(out).output().unwrap()
}

#[track_caller]
fn stack(night: &MadeUpSequence, file_type: FileType) -> Stacked {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write(photos.path(), file_type).unwrap();
    let output = run(&["--draw-skyline"], photos.path(), out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    let picture = |name| {
        image::open(out.path().join(name))
            .unwrap_or_else(|reason| panic!("{name}: {reason}"))
            .into_rgb16()
    };
    Stacked {
        picture: picture("stack.tif"),
        skyline: picture("skyline.tif"),
        report: serde_json::from_slice(&fs::read(out.path().join("report.json")).unwrap()).unwrap(),
        said: String::from_utf8(output.stdout).unwrap(),
    }
}

impl Stacked {
    fn light(&self, x: u32, y: u32) -> [f64; 3] {
        self.picture.get_pixel(x, y).0.map(to_light)
    }

    /// Whether a point is tinted as foreground, by at least half of the whole tint. The line is a little soft.
    fn is_foreground(&self, x: u32, y: u32) -> bool {
        let [plain, tinted] =
            [&self.picture, &self.skyline].map(|picture| to_light(picture.get_pixel(x, y).0[0]));
        tinted - plain > 0.08
    }
}

/// Everything further than `close` pixels from where the land was drawn has to be on the right side of the skyline.
#[track_caller]
fn assert_skyline_is_right(night: &MadeUpSequence, stacked: &Stacked, close: u32) {
    let land = night.foreground.unwrap();
    for x in close..night.width - close {
        let around = x - close..=x + close;
        let tops = around.map(|x| land.top_at(x));
        let (highest, lowest) = (tops.clone().min().unwrap(), tops.max().unwrap());
        for y in 0..night.height {
            let is_foreground = stacked.is_foreground(x, y);
            assert!(
                !is_foreground || y + close >= highest,
                "({x}, {y}) is sky, and the land starts at {highest}"
            );
            assert!(
                is_foreground || y < lowest + close,
                "({x}, {y}) is land, which starts at {lowest}"
            );
        }
    }
}

#[test]
fn the_skyline_is_where_the_land_begins() {
    let night = MadeUpSequence {
        foreground: Some(LAND),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// A camera that stood on its side saw the land at the side of its sensor.
#[test]
fn the_skyline_is_found_in_pictures_that_were_turned() {
    for turned in [Turned::Left, Turned::Right, Turned::UpsideDown] {
        let night = MadeUpSequence {
            foreground: Some(LAND),
            exposure_seconds: 58.0,
            camera: Camera {
                turned: vec![turned],
                ..noisy()
            },
            ..Default::default()
        };

        let stacked = stack(&night, FileType::Raw);

        let [last_x, last_y] = [night.width - 1, night.height - 1];
        for (x, y) in (0..=last_x).flat_map(|x| (0..=last_y).map(move |y| (x, y))) {
            // Everything from here down is land. How far its rocks reach above that differs from place to place.
            let is_land = y > LAND.top + 3;
            if !is_land && y + 63 > LAND.top {
                continue;
            }
            let (column, row) = match turned {
                Turned::No => (x, y),
                Turned::Left => (y, last_x - x),
                Turned::Right => (last_y - y, x),
                Turned::UpsideDown => (last_x - x, last_y - y),
            };
            let found = stacked.is_foreground(column, row);
            assert_eq!(found, is_land, "{turned:?}: ({x}, {y}) on the sensor");
        }
    }
}

/// How far the light of the land is spread around what it should be, in green (the sigma of a Gaussian).
fn noise_of_land(night: &MadeUpSequence, stacked: &Stacked) -> f64 {
    let land = night.foreground.unwrap();
    let places = (0..night.width).flat_map(|x| (land.top..night.height).map(move |y| (x, y)));
    let mut off: Vec<_> = places
        .map(|(x, y)| (stacked.light(x, y)[1] - land.light[1]).abs())
        .collect();
    off.sort_by(f64::total_cmp);
    1.48 * off[off.len() / 2]
}

/// The night sky comes from 16 frames at most. Four times as many as in a short night have half of its noise.
#[test]
fn the_land_is_averaged_from_all_dark_frames() {
    let night = |frames| MadeUpSequence {
        frames,
        exposure_seconds: 58.0,
        foreground: Some(LAND),
        camera: noisy(),
        ..Default::default()
    };

    let [short, long] = [24, 96].map(|frames| {
        let night = night(frames);
        noise_of_land(&night, &stack(&night, FileType::Raw))
    });

    assert!(
        long < 0.6 * short,
        "the noise is {long:.6} with 96 frames and {short:.6} with 24"
    );
}

/// The land has to have its own light everywhere, give or take a part of it.
#[track_caller]
fn assert_land_is_clean(night: &MadeUpSequence, stacked: &Stacked, tolerance: f64) {
    let land = night.foreground.unwrap();
    for (x, y) in (0..night.width).flat_map(|x| (land.top..night.height).map(move |y| (x, y))) {
        let light = stacked.light(x, y);
        let is_clean = (0..3).all(|n| (light[n] / land.light[n] - 1.0).abs() < tolerance);
        assert!(is_clean, "the land at ({x}, {y}) has the light {light:.4?}");
    }
}

#[test]
fn frames_in_which_something_lit_the_land_are_left_out() {
    let night = MadeUpSequence {
        foreground: Some(LAND),
        lit_frames: vec![3, 4, 12, 20],
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.02);
}

/// Beside a busy road, something lights up the land more often than not.
#[test]
fn land_that_is_lit_in_most_frames_is_taken_from_the_others() {
    let night = MadeUpSequence {
        frames: 30,
        foreground: Some(LAND),
        lit_frames: (0..30).filter(|frame| frame % 5 < 3).collect(),
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.02);
}

/// The headlights of a car far away are small, so the land around them stays as dark as ever. The night sky comes from
/// some of the same frames.
#[test]
fn moving_lights_are_left_out() {
    let lamp = |x, light| Lamp {
        place: (x, 200.0),
        light: [light, 0.8 * light, 0.5 * light],
    };
    let night = MadeUpSequence {
        foreground: Some(LAND),
        lamps: vec![lamp(60.0, 0.9), lamp(100.0, 0.3), lamp(140.0, 0.1)],
        lamps_lit: 10..13,
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.1);
}

/// Frames that collected a quarter of the light have to be made four times as bright, and so is their noise. If they
/// counted as much as the others, the land would have twice as much noise with them as without them.
#[test]
fn noisier_frames_count_less() {
    let sensitivity = |iso, strength| Sensitivity {
        iso: Some(iso),
        aperture: None,
        strength,
    };
    let good = MadeUpSequence {
        frames: 32,
        sensitivity: sensitivity(1600, 1.0),
        exposure_seconds: 58.0,
        foreground: Some(LAND),
        camera: noisy(),
        ..Default::default()
    };
    let with_worse = MadeUpSequence {
        frames: 56,
        later_sensitivity: vec![(32, sensitivity(400, 0.25))],
        ..good.clone()
    };

    let [without, with] =
        [good, with_worse].map(|night| noise_of_land(&night, &stack(&night, FileType::Raw)));

    assert!(
        with < 1.1 * without,
        "the noise is {with:.6} with the worse frames and {without:.6} without them"
    );
}

/// A sky with so many stars that they pass almost everywhere.
fn crowded_sky() -> Vec<Star> {
    let star = |number: u32| {
        // Neither the distances nor the directions follow each other evenly.
        let number = f64::from(number);
        let light = 0.08 + 0.5 * (0.618 * number).fract().powi(4);
        Star {
            // As many in each part of the sky.
            distance: 286.0 * (0.7549 * number).fract().sqrt(),
            angle: 360.0 * (0.5698 * number).fract(),
            colour: [light, light, 0.9 * light],
        }
    };
    (0..700).map(star).collect()
}

/// A wreck: a mast that is 3 pixels wide, and a wall with a hole in it.
#[test]
fn a_thin_mast_and_a_small_hole_stay_intact() {
    let wall = |columns, rows, hole| Wall {
        columns,
        rows,
        hole,
    };
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        walls: vec![
            wall(100..103, 90..180, None),
            wall(228..300, 114..180, Some((248..280, 126..158))),
        ],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // The mast, with its tip a little rounded.
    for y in 94..180 {
        assert!(stacked.is_foreground(101, y), "the mast is missing at {y}");
        for x in [94, 108] {
            assert!(
                !stacked.is_foreground(x, y),
                "({x}, {y}) is beside the mast"
            );
        }
    }
    for (x, y) in (251..277).flat_map(|x| (129..155).map(move |y| (x, y))) {
        assert!(!stacked.is_foreground(x, y), "({x}, {y}) is in the hole");
    }
    let is_land = |x, y| y >= 180 || night.walls.iter().any(|wall| wall.is_at(x, y));
    // The trails go right up to the land: next to it, as much of the light of the frames is left as elsewhere.
    let frames: Vec<_> = (0..night.frames).map(|frame| night.light(frame)).collect();
    let brightest = |x: u32, y: u32| {
        let light = frames
            .iter()
            .map(|frame| frame[(y * night.width + x) as usize][1]);
        light.fold(0.0, f64::max)
    };
    let (mut close, mut others) = ([0.0; 2], [0.0; 2]);
    for (x, y) in (3..night.width - 3).flat_map(|x| (3..177).map(move |y| (x, y))) {
        let light = stacked.light(x, y);
        if is_land(x, y) {
            let is_right = (0..3).all(|n| (light[n] / LAND.light[n] - 1.0).abs() < 0.05);
            assert!(
                is_right,
                "the wreck has the light {light:.4?} at ({x}, {y})"
            );
            continue;
        }
        let is_close = (x - 2..=x + 2).any(|x| (y - 2..=y + 2).any(|y| is_land(x, y)));
        let sums = if is_close { &mut close } else { &mut others };
        sums[0] += light[1];
        sums[1] += brightest(x, y);
    }
    let [close, others] = [close, others].map(|[stacked, brightest]| stacked / brightest);
    assert!(
        (close / others - 1.0).abs() < 0.02,
        "{close:.3} of the light is left next to the wreck, and {others:.3} elsewhere"
    );
}

/// The sea is as bright as the sky and has its colour, so there is no edge between them. Only the waves are never the
/// same.
#[test]
fn the_sea_is_foreground_although_it_looks_like_the_sky() {
    /// The waves start somewhere in a square of 8 pixels.
    const CLOSE: u32 = 12;
    let night = MadeUpSequence {
        // So many average the waves out.
        frames: 60,
        sea: Some(Sea {
            top: 170,
            waves: 0.2,
        }),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    for (x, y) in (0..night.width).flat_map(|x| (0..night.height).map(move |y| (x, y))) {
        if y.abs_diff(170) >= CLOSE {
            assert_eq!(stacked.is_foreground(x, y), y > 170, "at ({x}, {y})");
        }
    }
}

/// The twigs of a tree. Stars shine through between them, so in most places around there the sky is half hidden.
#[test]
fn twigs_close_together_stay_intact() {
    let twigs: Vec<_> = (90..170).step_by(8).collect();
    let twig = |&x: &u32| Wall {
        columns: x..x + 4,
        rows: 40..180,
        hole: None,
    };
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        walls: twigs.iter().map(twig).collect(),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    for y in 44..180 {
        for x in &twigs {
            let is_there = stacked.is_foreground(x + 1, y);
            assert!(is_there, "the twig at {x} is missing at {y}");
        }
        for x in [80, 180] {
            assert!(!stacked.is_foreground(x, y), "({x}, {y}) is beside them");
        }
    }
}

/// The air right above the horizon takes away half of the light. That is as much as some land differs from the sky,
/// but it happens little by little.
#[test]
fn a_sky_that_fades_towards_the_horizon_is_sky() {
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(LAND),
        haze: 0.5,
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// The first frames are from the dusk, so the foreground and the night sky don't come from the same ones. The light must
/// not jump from one row to the next, except where the land begins.
#[test]
fn no_seam_shows_along_the_skyline() {
    let land = Foreground { rocks: 0.0, ..LAND };
    let night = MadeUpSequence {
        frames: 60,
        dusk: Some(Dusk {
            light: [0.08, 0.12, 0.2],
            halves_after: 4.0,
        }),
        foreground: Some(land),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // The middle one in a row is no star.
    let light_of_row = |y: u32| {
        [0, 1, 2].map(|colour| {
            let row = (0..night.width).map(|x| stacked.light(x, y)[colour]);
            let mut row: Vec<_> = row.collect();
            row.sort_by(f64::total_cmp);
            row[row.len() / 2]
        })
    };
    for y in (land.top - 30..land.top + 30).filter(|&y| y != land.top) {
        let [above, light] = [y - 1, y].map(light_of_row);
        let is_smooth = (0..3).all(|n| (light[n] / above[n] - 1.0).abs() < 0.01);
        assert!(
            is_smooth,
            "row {y} has {light:.4?}, the one above {above:.4?}"
        );
    }
}

/// Without enough stars nobody knows where the sky is, and a plain stack is only the brightest light. In both, the
/// picture stays as it was, and the command says why there is no skyline.
#[test]
fn without_a_skyline_the_command_says_why() {
    let starless = MadeUpSequence {
        stars: Vec::new(),
        foreground: Some(LAND),
        ..Default::default()
    };
    let starry = MadeUpSequence {
        foreground: Some(LAND),
        ..Default::default()
    };
    for (night, options, reason) in [
        (
            starless,
            &["--draw-skyline"][..],
            "because that takes the sky model",
        ),
        (
            starry,
            &["--draw-skyline", "--plain"],
            "because a plain stack has no foreground of its own",
        ),
    ] {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        night.write(photos.path(), FileType::Tiff16).unwrap();
        // It is from an earlier stack.
        fs::write(out.path().join("skyline.tif"), "old").unwrap();

        let output = run(options, photos.path(), out.path());

        assert!(output.status.success());
        assert!(!out.path().join("skyline.tif").exists());
        let said = String::from_utf8(output.stdout).unwrap();
        let expected = format!("There is no skyline.tif, {reason}");
        assert!(said.contains(&expected), "it said: {said}");
    }
}

/// They pass so little of it that what a place without stars costs is nearly nothing.
#[test]
fn a_handful_of_stars_are_enough_in_a_large_picture() {
    let night = MadeUpSequence {
        width: 6000,
        height: 4000,
        frames: 3,
        stars: MadeUpSequence::default().stars[..25].to_vec(),
        foreground: Some(Foreground {
            top: 3400,
            rocks: 0.0,
            ..LAND
        }),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    assert!((sky - 3400.0 / 4000.0).abs() < 0.01, "{sky} of it is sky");
}

#[test]
fn the_report_says_how_much_of_the_picture_is_sky() {
    let night = MadeUpSequence {
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    assert!((sky - 180.0 / 240.0).abs() < 0.01, "{sky} of it is sky");
    let said = &stacked.said;
    assert!(said.contains("tinted in skyline.tif"), "it said: {said}");
}
