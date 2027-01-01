//! Checks what becomes of made-up nights in which the camera moved: with its land and all its stars, as when somebody
//! bumps into the tripod or one of its legs sinks.

use std::fs;
use std::path::Path;
use std::process::Command;

use made_up_sequences::{
    Camera, CameraTurn, Clouds, Dusk, FileType, Fog, Lens, LightOnLand, MadeUpSequence, Mosaic,
    PaintedLand, Projection, Random, Rotation, Shadow, Star, Turned, View,
};

mod command;
mod hardware;
#[path = "camera_movement/moved_nights.rs"]
mod moved_nights;
mod random_nights;
mod srgb;

const WIDTH: u32 = 900;
const HEIGHT: u32 = 600;

/// How far down the hills start.
fn hills(x: f64) -> f64 {
    440.0 + 25.0 * (x / 70.0).sin() + 12.0 * (x / 23.0).cos()
}

/// Hills with trees and rocks under a sky full of stars, for 80 minutes.
fn night() -> MadeUpSequence {
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.012, 0.011, 0.009], 2.0, |x, y| hills(x) - y);
    land.stick(
        [0.004, 0.005, 0.005],
        (640.0, 460.0),
        (655.0, 330.0),
        (9.0, 4.0),
    );
    land.roughen(0.5, 9.0, &mut Random::new(5));
    MadeUpSequence {
        width: WIDTH,
        height: HEIGHT,
        view: Some(View {
            north_pole: [0.2, -0.35, 0.9],
            // Like 17 mm on a full-frame camera.
            lens: Lens {
                projection: Projection::Rectilinear,
                focal_length: 430.0,
                centre: (452.0, 297.0),
                distortion: [-0.08, 0.04],
            },
        }),
        stars: Star::all_over_the_sky(2500, 0.02, 1),
        painted_land: Some(land),
        frames: 40,
        exposure_seconds: 118.0,
        dead_seconds: 2.0,
        ..Default::default()
    }
}

/// Somebody bumps into the camera before a frame.
fn bump(before: u32, axis: [f64; 3], degrees: f64) -> CameraTurn {
    CameraTurn {
        between: [before - 1, before],
        rotation: Rotation { axis, degrees },
    }
}

/// The camera sinks slowly from one frame to a later one.
fn drift(between: [u32; 2], axis: [f64; 3], degrees: f64) -> CameraTurn {
    CameraTurn {
        between,
        rotation: Rotation { axis, degrees },
    }
}

/// A picture, with the light of each point from 0 to 1.
struct Picture {
    width: usize,
    light: Vec<[f64; 3]>,
}

impl Picture {
    fn open(path: &Path) -> Self {
        let picture = image::open(path).unwrap().into_rgb16();
        Self {
            width: picture.width() as usize,
            light: (picture.pixels())
                .map(|point| point.0.map(srgb::to_light))
                .collect(),
        }
    }

    fn height(&self) -> usize {
        self.light.len() / self.width
    }

    fn at(&self, x: usize, y: usize) -> [f64; 3] {
        self.light[y * self.width + x]
    }
}

struct Stacked {
    picture: Picture,
    /// The picture with the paths of the stars, and with the land tinted. Without a sky model there is none.
    paths: Option<Picture>,
    /// A plain stack has none.
    skyline: Option<Picture>,
    report: serde_json::Value,
    /// What the command said.
    said: String,
}

impl Stacked {
    /// Where the picture starts in the frames, whose edge is cut off after the camera moved.
    fn corner(&self) -> [usize; 2] {
        let part = &self.report["camera_movement"]["cropped_to"];
        ["left", "top"].map(|side| part[side].as_u64().unwrap_or(0) as usize)
    }

    /// For each frame, how far the picture is from where it is in most frames.
    fn moved_pixels(&self) -> Vec<f64> {
        let moved = &self.report["camera_movement"]["moved_pixels"];
        serde_json::from_value(moved.clone()).unwrap()
    }

    fn moves(&self) -> Vec<Move> {
        let moves = &self.report["camera_movement"]["moves"];
        serde_json::from_value(moves.clone()).unwrap()
    }
}

#[derive(Debug, serde::Deserialize)]
struct Move {
    between: [String; 2],
    pixels: f64,
    kind: String,
}

#[track_caller]
fn stack(night: &MadeUpSequence) -> Stacked {
    stack_on("processor", night, FileType::Tiff16)
}

#[track_caller]
fn stack_on(hardware: &str, night: &MadeUpSequence, file_type: FileType) -> Stacked {
    // Many tests run at once, and more threads would only wait for each other.
    stack_with_threads("2", hardware, night, file_type)
}

#[track_caller]
fn stack_with_threads(
    threads: &str,
    hardware: &str,
    night: &MadeUpSequence,
    file_type: FileType,
) -> Stacked {
    stack_with(&[], threads, hardware, night, file_type)
}

#[track_caller]
fn stack_with(
    options: &[&str],
    threads: &str,
    hardware: &str,
    night: &MadeUpSequence,
    file_type: FileType,
) -> Stacked {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write(photos.path(), file_type).unwrap();
    let mut command = Command::new(command::path());
    command.env("RAYON_NUM_THREADS", threads);
    command.args(["stack", "--draw-paths", "--draw-skyline", "--on", hardware]);
    command.args(options);
    let command = command.arg(photos.path()).arg("--out").arg(out.path());
    let output = command.output().unwrap();
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    let report = fs::read_to_string(out.path().join("report.json")).unwrap();
    let picture = |name| {
        let path = out.path().join(name);
        path.exists().then(|| Picture::open(&path))
    };
    Stacked {
        picture: picture("stack.tif").unwrap(),
        paths: picture("paths.tif"),
        skyline: picture("skyline.tif"),
        report: serde_json::from_str(&report).unwrap(),
        said: String::from_utf8(output.stdout).unwrap(),
    }
}

/// How far the picture of one frame moved until another one at its worst place: a corner, the middle of a side, or its middle.
fn moved(night: &MadeUpSequence, from: u32, to: u32) -> f64 {
    let [right, bottom] = [WIDTH, HEIGHT].map(|size| f64::from(size) - 1.0);
    let middle = [right / 2.0, bottom / 2.0];
    let places = [0.0, middle[0], right].map(|x| [0.0, middle[1], bottom].map(|y| (x, y)));
    let far = places.as_flattened().iter().map(|&place| {
        let there = night.seen_at(night.unturned(place, from), to);
        (there.0 - place.0).hypot(there.1 - place.1)
    });
    far.fold(0.0, f64::max)
}

/// Checks for each frame how far the report says that it moved.
#[track_caller]
fn assert_each_frame_is_known(night: &MadeUpSequence, stacked: &Stacked, within: f64) {
    let movement = &stacked.report["camera_movement"];
    assert!(!movement.is_null(), "{}", stacked.said);
    let far = stacked.moved_pixels();
    let steady = far.iter().position(|&far| far == 0.0).unwrap();
    for (frame, far) in far.iter().enumerate() {
        let moved = moved(night, steady as u32, frame as u32);
        assert!(
            (far - moved).abs() < within,
            "frame {frame} moved by {moved:.2} pixels, and not by {far:.2}"
        );
    }
}

#[test]
fn a_bump_is_reported_with_how_far_the_picture_moved() {
    let mut night = night();
    night.camera_turns = vec![bump(28, [0.4, 1.0, 0.3], 0.5)];
    let expected = moved(&night, 27, 28);
    assert!(expected > 5.0, "{expected}");

    let stacked = stack(&night);

    let moves = stacked.moves();
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0].between, ["frame-0028.tif", "frame-0029.tif"]);
    assert_eq!(moves[0].kind, "bump");
    let pixels = moves[0].pixels;
    assert!(
        (pixels - expected).abs() < 0.25,
        "it moved by {expected}, and not by {pixels}"
    );
    let said = &stacked.said;
    let expected =
        format!("The camera was bumped once, by {pixels:.1} pixels. 12 frames are straightened");
    assert!(said.contains(&expected), "{said}");
}

/// A fisheye squeezes its edge, so there the picture moves less than in the middle.
#[test]
fn how_far_the_picture_of_a_fisheye_moved_is_told_by_its_middle() {
    let mut night = night();
    night.view.as_mut().unwrap().lens = Lens {
        projection: Projection::Equisolid,
        focal_length: 340.0,
        centre: (450.0, 299.0),
        distortion: [0.0; 2],
    };
    night.camera_turns = vec![bump(28, [-0.5, 0.9, 0.0], 1.2)];
    let place = (450.0, 299.0);
    let (before, after) = (night.seen_at(place, 27), night.seen_at(place, 28));
    let in_the_middle = (before.0 - after.0).hypot(before.1 - after.1);

    let moves = stack(&night).moves();

    assert_eq!(moves.len(), 1, "{moves:?}");
    let pixels = moves[0].pixels;
    assert!(
        (pixels - in_the_middle).abs() < 0.25,
        "it moved by {in_the_middle}, and not by {pixels}"
    );
}

const NOBODY_CAN_TELL: &str = "Nobody can tell whether the camera moved";

/// The stars can't be followed over such a bump, and no part of the land looks as before. Then the engine may not say that
/// the camera stood still. After three large bumps, it finds another answer each time that it looks.
#[test]
fn nobody_can_tell_how_a_camera_moved_that_was_turned_too_far() {
    let (up, aside) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    for bumps in [
        vec![bump(28, [0.3, -0.2, 1.0], 6.0)],
        vec![bump(9, up, 5.0), bump(18, aside, 5.0), bump(27, up, -5.0)],
    ] {
        let mut night = night();
        night.frames = 36;
        night.camera_turns = bumps;

        let stacked = stack(&night);

        let movement = stacked.report.get("camera_movement");
        assert_eq!(movement, Some(&serde_json::Value::Null));
        let said = &stacked.said;
        assert!(said.contains(NOBODY_CAN_TELL), "{said}");
    }
}

/// The land and the stars are fine in these photos. There are just too few of them.
#[test]
fn what_it_takes_to_follow_the_camera_is_said() {
    let mut night = night();
    night.frames = 2;

    let stacked = stack(&night);

    let said = &stacked.said;
    assert!(said.contains(NOBODY_CAN_TELL), "{said}");
    assert!(said.contains("at least three photos"), "{said}");
    assert!(said.contains("no fog in front of it"), "{said}");
}

#[test]
fn a_tripod_that_sinks_slowly_is_found_to_a_fraction_of_a_pixel() {
    let mut night = night();
    // Nobody could see this from one frame to the next.
    night.camera_turns = vec![drift([0, 39], [1.0, 0.1, -0.2], 0.6)];
    let expected = moved(&night, 0, 39);
    assert!(expected > 5.0 && expected < 39.0 * 0.4, "{expected}");

    let stacked = stack(&night);

    let moves = stacked.moves();
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0].kind, "drift");
    let pixels = moves[0].pixels;
    assert!(
        (pixels - expected).abs() < 0.4,
        "it moved by {expected}, and not by {pixels}"
    );
    let said = &stacked.said;
    let by = format!("The camera moved slowly, by {pixels:.1} pixels. ");
    assert!(said.contains(&by), "{said}");
    // The frame that the others are turned back to is one from the middle, or the edge would be cut off further.
    let far = stacked.moved_pixels();
    let furthest = far.iter().copied().fold(0.0, f64::max);
    assert!(furthest < 0.65 * expected, "{far:?}");
}

/// After a bump by five degrees, the sky turns about another place of the picture, which must not look like slow movement.
#[test]
fn a_large_bump_doesnt_look_like_slow_movement_too() {
    for axis in [[1.0, 0.0, 0.0], [0.3, 1.0, 0.2]] {
        let mut night = night();
        night.camera_turns = vec![bump(20, axis, 5.0)];
        let expected = moved(&night, 0, 39);
        assert!(expected > 60.0, "{expected}");

        let stacked = stack(&night);

        let moves = stacked.moves();
        assert_eq!(moves.len(), 1, "{axis:?}: {moves:?}");
        assert_eq!(moves[0].kind, "bump");
        assert_each_frame_is_known(&night, &stacked, 0.5);
    }
}

/// On its side, most of all in the corners. In the middle of a short sequence, half of the frames are on each side of the
/// bump. Two bumps about different axes have to be put together as turns, not as sums.
#[test]
fn a_camera_that_is_turned_far_is_followed() {
    let up = [1.0, 0.0, 0.0];
    let aside = [0.0, 1.0, 0.0];
    let on_its_side = [0.0, 0.0, 1.0];
    // Nights of 8 frames don't show exactly what the lens does.
    for (frames, bumps, within) in [
        (30, vec![bump(13, on_its_side, 3.0)], 0.4),
        (8, vec![bump(4, [0.2, -1.0, 0.6], 1.5)], 0.8),
        (8, vec![bump(4, [1.0, 0.2, 0.3], 2.0)], 1.0),
        (8, vec![bump(4, [1.0, 0.2, 0.3], 3.0)], 2.2),
        (36, vec![bump(12, up, 3.0), bump(24, aside, 3.0)], 0.4),
        (36, vec![bump(12, up, 4.0), bump(24, aside, 4.0)], 2.0),
    ] {
        let mut night = night();
        night.frames = frames;
        night.camera_turns = bumps;

        let stacked = stack(&night);

        assert_each_frame_is_known(&night, &stacked, within);
    }
}

/// A large bump while the tripod sinks, in front of dark and noisy land. In one round, only the land finds an answer. It is far
/// off, and the stars don't confirm it, but the sky model happens to fit it best. With other angles, that doesn't happen.
#[test]
fn what_the_stars_dont_confirm_is_no_answer() {
    let mut night = night();
    night.camera.noise = 20.0;
    night.camera.noise_of_light = 20_000.0;
    let sky = night.sky;
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    let hills = |x: f64| 432.0 + 24.0 * (x / 70.0).sin() + 12.0 * (x / 23.0).cos();
    land.paint(sky.map(|light| 0.13 * light), 2.0, |x, y| hills(x) - y);
    land.stick(
        sky.map(|light| 0.052 * light),
        (630.0, 452.0),
        (648.0, 312.0),
        (9.0, 4.0),
    );
    land.roughen(0.34, 9.0, &mut Random::new(50078));
    night.painted_land = Some(land);
    night.stars = Star::all_over_the_sky(4867, 0.02, 50001);
    let view = night.view.as_mut().unwrap();
    view.north_pole = [0.59, -0.73, -0.95];
    view.lens.focal_length = 600.0;
    night.frames = 70;
    night.exposure_seconds = 36.0;
    night.camera_turns = vec![
        drift([0, 69], [-0.22, 1.30, -0.69], 0.178009),
        bump(48, [1.18, -0.18, -1.34], 7.388827),
    ];

    let stacked = stack_on("processor", &night, FileType::Raw);

    // It may also say that nobody can tell.
    if !stacked.report["camera_movement"].is_null() {
        assert_each_frame_is_known(&night, &stacked, 0.8);
    }
}

/// In fog that creeps past dark land, there is nothing else to see. It doesn't take the stars along.
#[test]
fn fog_in_front_of_dark_land_is_no_movement() {
    let mut night = night();
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.0006, 0.00055, 0.00045], 2.0, |x, y| hills(x) - y);
    land.roughen(0.5, 9.0, &mut Random::new(5));
    night.painted_land = Some(land);
    night.exposure_seconds = 18.0;
    night.fog = Some(Fog {
        rows: 470.0..600.0,
        step: 0.7,
        light: [0.015, 0.018, 0.03],
        wisps: 12.0,
        lives: f64::INFINITY,
    });

    let stacked = stack(&night);

    // It may also say that nobody can tell.
    let movement = &stacked.report["camera_movement"];
    assert!(movement["cropped_to"].is_null(), "{movement}");
    assert_eq!(stacked.picture.light.len(), (WIDTH * HEIGHT) as usize);
}

/// The sky seems to turn about another pole then, which looks as if the lens were another one. In noisy photos, the stars of
/// two frames in a row don't show that.
#[test]
fn a_tripod_that_sinks_isnt_taken_for_fog() {
    let sinks = |by| drift([0, 59], [1.0, 0.2, 0.2], by);
    for (north_pole, exposure_seconds, turns) in [
        ([0.0, -0.1, -1.0], 58.0, vec![sinks(0.8)]),
        (
            [0.2, -0.35, 0.9],
            28.0,
            vec![sinks(1.0), bump(30, [0.3, 1.0, 0.1], 0.8)],
        ),
    ] {
        let mut night = noisy_night(0.5, 30.0, &mut Random::new(5));
        night.view.as_mut().unwrap().north_pole = north_pole;
        night.frames = 60;
        night.exposure_seconds = exposure_seconds;
        night.camera_turns = turns;

        let stacked = stack_on("processor", &night, FileType::Raw);

        assert_each_frame_is_known(&night, &stacked, 0.5);
    }
}

/// Faster than this, every single photo would be blurred.
#[test]
fn a_tripod_that_sinks_faster_is_found_too() {
    let mut night = night();
    // By about 0.9 pixels from each frame to the next
    night.camera_turns = vec![drift([0, 39], [1.0, 0.1, -0.2], 2.4)];

    let stacked = stack(&night);

    let moved_pixels = stacked.moved_pixels();
    let steady = moved_pixels.iter().position(|&moved| moved == 0.0).unwrap();
    for (frame, said) in moved_pixels.iter().enumerate() {
        let really = moved(&night, steady as u32, frame as u32);
        assert!(
            (said - really).abs() < 0.2,
            "frame {frame} moved by {really:.2} pixels, and not by {said:.2}"
        );
    }
    assert_eq!(stacked.moves().len(), 1, "{:?}", stacked.moves());
}

/// It stands still before, in between and afterwards, and the third movement is as fast as a drift can be.
#[test]
fn each_slow_movement_is_listed_from_when_it_started_until_it_stopped() {
    let axis = [1.0, 0.1, -0.2];
    for drifts in [
        vec![([2, 12], 0.3)],
        vec![([5, 12], 0.2), ([25, 32], -0.2)],
        vec![([10, 18], 0.6)],
        // The first one is the smaller one.
        vec![([4, 11], 0.15), ([20, 35], -0.5)],
    ] {
        let mut night = night();
        let turns = drifts.iter().map(|&(between, by)| drift(between, axis, by));
        night.camera_turns = turns.collect();

        let stacked = stack(&night);

        let moves = stacked.moves();
        assert_eq!(moves.len(), drifts.len(), "{drifts:?}: {moves:?}");
        for (found, (between, _)) in moves.iter().zip(&drifts) {
            assert_eq!(found.kind, "drift");
            let frames = found.between.each_ref().map(|name| {
                let number = name["frame-".len()..].split('.').next().unwrap();
                number.parse::<u32>().unwrap() - 1
            });
            for (said, really) in frames.into_iter().zip(*between) {
                assert!(said.abs_diff(really) <= 2, "{between:?}, not {frames:?}");
            }
            let expected = moved(&night, between[0], between[1]);
            let pixels = found.pixels;
            assert!(
                (pixels - expected).abs() < 0.4,
                "{between:?}: it moved by {expected}, and not by {pixels}"
            );
        }
    }
}

/// Somebody bumps into the tripod three times before they are past it.
#[test]
fn one_large_bump_between_small_ones_is_no_slow_movement() {
    let mut night = night();
    let axis = [0.4, 1.0, 0.3];
    let bumps = [(10, 0.2), (11, 2.0), (12, 0.15)];
    night.camera_turns = bumps
        .map(|(before, degrees)| bump(before, axis, degrees))
        .to_vec();

    let stacked = stack(&night);

    let kinds: Vec<_> = stacked.moves().into_iter().map(|one| one.kind).collect();
    assert_eq!(kinds, ["bump"; 3]);
}

/// The bump makes more than half of the way, but not all of these steps are bumps because of that.
#[test]
fn a_bump_while_the_tripod_sinks_is_listed_once() {
    let mut night = night();
    // By more than a pixel from each frame to the next
    let axis = [1.0, 0.1, -0.2];
    night.camera_turns = vec![drift([5, 30], axis, 2.0), bump(18, axis, 2.5)];

    let stacked = stack(&night);

    let moves = stacked.moves();
    let kinds: Vec<_> = moves.iter().map(|one| one.kind.as_str()).collect();
    assert_eq!(kinds, ["drift", "bump", "drift"], "{moves:?}");
    assert_eq!(moves[1].between, ["frame-0018.tif", "frame-0019.tif"]);
}

/// Many large steps in a row are one movement if they lead somewhere. In a gust of wind they don't.
#[test]
fn a_camera_that_shakes_doesnt_move_slowly() {
    let mut night = night();
    // It turns there and back, twice.
    let shakes = [(10, 0.2), (11, -0.2), (12, 0.2), (13, -0.2)];
    let axis = [0.4, 1.0, 0.3];
    night.camera_turns = shakes
        .map(|(before, degrees)| bump(before, axis, degrees))
        .to_vec();

    let stacked = stack(&night);

    let kinds: Vec<_> = stacked.moves().into_iter().map(|one| one.kind).collect();
    assert_eq!(kinds, ["bump"; 4]);
}

/// On land that is almost black, the hot pixels of the sensor are the brightest there is. They never move, whatever the
/// camera does.
#[test]
fn hot_pixels_on_dark_land_dont_hide_that_the_tripod_sinks() {
    let mut night = night();
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.0004; 3], 2.0, |x, y| hills(x) - y);
    land.roughen(0.4, 9.0, &mut Random::new(5));
    night.painted_land = Some(land);
    night.hot_pixels = Some((2_000, 0.3));
    night.camera.noise = 5.0;
    night.camera_turns = vec![drift([0, 39], [1.0, 0.1, -0.2], 0.6)];
    let expected = moved(&night, 0, 39);

    let stacked = stack_on("processor", &night, FileType::Raw);

    let moves = stacked.moves();
    assert_eq!(moves.len(), 1, "{moves:?}");
    let pixels = moves[0].pixels;
    assert!(
        (pixels - expected).abs() < 0.5,
        "it moved by {expected}, and not by {pixels}"
    );
}

/// Once the sensor is warm, single points of it light up in one frame. In one colour alone, they can even look darker than
/// black.
#[test]
fn a_few_points_that_blink_dont_hide_that_the_tripod_sinks_a_little() {
    let mut night = night();
    night.blinking_pixels = Some((14..40, 10, 0.5));
    night.camera_turns = vec![drift([0, 39], [1.0, 0.1, -0.2], 0.14)];
    let expected = moved(&night, 0, 39);
    assert!((1.5..2.5).contains(&expected), "{expected}");

    let stacked = stack_on("processor", &night, FileType::Raw);

    let moves = stacked.moves();
    assert_eq!(moves.len(), 1, "{moves:?}");
    let pixels = moves[0].pixels;
    assert!(
        (pixels - expected).abs() < 0.5,
        "it moved by {expected}, and not by {pixels}"
    );
    let clearly = (stacked.moved_pixels().iter())
        .filter(|&&far| far > 0.7)
        .count();
    let straightened = &stacked.report["camera_movement"]["straightened"];
    let straightened = straightened.as_array().unwrap().len();
    assert!(
        clearly > 5 && straightened >= clearly,
        "{straightened} of {clearly}"
    );
}

#[test]
fn a_camera_that_stands_still_leaves_everything_as_it_is() {
    let stacked = stack(&night());

    assert!(stacked.moves().is_empty(), "{:?}", stacked.moves());
    let said = &stacked.said;
    assert!(
        !["bumped", "slowly", NOBODY_CAN_TELL]
            .iter()
            .any(|words| said.contains(words)),
        "{said}"
    );
    let movement = &stacked.report["camera_movement"];
    assert_eq!(movement["straightened"].as_array().unwrap().len(), 0);
    assert!(movement["cropped_to"].is_null(), "{movement}");
    assert_eq!(stacked.picture.light.len(), (WIDTH * HEIGHT) as usize);
    let far = stacked.moved_pixels();
    assert!(far.iter().all(|&far| far < 0.2), "{far:?}");
}

/// How much a picture differs from that of a steady camera inside a rectangle, as a part of its light.
fn difference(
    stacked: &Stacked,
    steady: &Stacked,
    [left, top, right, bottom]: [usize; 4],
) -> [f64; 3] {
    let [cut_left, cut_top] = stacked.corner();
    let (mut apart, mut light) = ([0.0; 3], [0.0; 3]);
    for (x, y) in (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))) {
        let (a, b) = (
            stacked.picture.at(x - cut_left, y - cut_top),
            steady.picture.at(x, y),
        );
        for colour in 0..3 {
            apart[colour] += (a[colour] - b[colour]).abs();
            light[colour] += b[colour];
        }
    }
    [0, 1, 2].map(|colour| apart[colour] / light[colour])
}

/// About half of the land, and a part of the sky with many trails.
const LAND: [usize; 4] = [40, 480, 860, 560];
const SKY: [usize; 4] = [40, 40, 860, 300];

/// How much the picture of a camera that moved may differ from that of a steady one, in the land and in the sky.
const HARDLY_ANY: [(&str, [usize; 4], f64); 2] = [("land", LAND, 0.02), ("sky", SKY, 0.08)];

#[test]
fn after_a_bump_the_picture_is_as_sharp_as_that_of_a_steady_camera() {
    let steady = stack(&night());
    let mut night = night();
    night.camera_turns = vec![bump(28, [0.4, 1.0, 0.3], 0.5)];

    let stacked = stack(&night);

    for (name, part, most) in HARDLY_ANY {
        let apart = difference(&stacked, &steady, part);
        println!("{name}: {apart:.3?}");
        assert!(apart.iter().all(|&apart| apart < most), "{name}: {apart:?}");
    }
}

/// With the edge cut off, everything in the picture is further left and further up than in the frames.
#[test]
fn what_is_said_and_drawn_about_the_picture_fits_it_after_its_edge_was_cut_off() {
    let mut night = night();
    night.camera_turns = vec![bump(28, [1.0, -1.0, 0.0], 2.5)];

    let stacked = stack(&night);

    let [left, top] = stacked.corner();
    assert!(left > 8 && top > 8, "{left} and {top} points are cut off");
    let picture = &stacked.picture;
    assert!(picture.width < WIDTH as usize && picture.height() < HEIGHT as usize);

    let centre = &stacked.report["sky_model"]["lens"]["centre"];
    let centre: [f64; 2] = serde_json::from_value(centre.clone()).unwrap();
    let expected = [452.0 - left as f64, 297.0 - top as f64];
    let off = (centre[0] - expected[0]).hypot(centre[1] - expected[1]);
    assert!(
        off < 3.0,
        "the lens's centre is at {centre:?}, and not at {expected:?}"
    );

    // The paths lie on the trails.
    let mut trails = vec![false; picture.light.len()];
    let seconds = [night.middle(0), night.middle(night.frames - 1)];
    for star in &night.stars {
        for step in 0..=2000 {
            let seconds = seconds[0] + (seconds[1] - seconds[0]) * f64::from(step) / 2000.0;
            let (x, y) = night.star_position(star, seconds);
            let (x, y) = (x - left as f64, y - top as f64);
            for (column, row) in (-2..=2).flat_map(|a| (-2..=2).map(move |b| (a, b))) {
                let (column, row) = (x.round() + f64::from(column), y.round() + f64::from(row));
                let is_inside = column >= 0.0
                    && row >= 0.0
                    && column < picture.width as f64
                    && row < picture.height() as f64;
                if is_inside && (column - x).hypot(row - y) <= 2.0 {
                    trails[row as usize * picture.width + column as usize] = true;
                }
            }
        }
    }
    let paths = stacked.paths.as_ref().unwrap();
    let is_drawn = |place: &usize| paths.light[*place] != picture.light[*place];
    let drawn: Vec<_> = (0..trails.len()).filter(is_drawn).collect();
    let on_trails = drawn.iter().filter(|&&place| trails[place]).count();
    assert!(drawn.len() > 1000, "only {} points are drawn", drawn.len());
    assert!(
        on_trails as f64 > 0.99 * drawn.len() as f64,
        "{on_trails} of {} points are on a trail",
        drawn.len()
    );

    // The tint starts where the hills do. Beside the tree, that is easy to tell.
    let skyline = stacked.skyline.as_ref().unwrap();
    let mut off = Vec::new();
    for x in (40..560).step_by(10) {
        let is_tinted = |y: usize| {
            let (before, after) = (picture.at(x - left, y), skyline.at(x - left, y));
            (0..3).any(|colour| (after[colour] - before[colour]).abs() > 0.08)
        };
        let start = (0..picture.height()).find(|&y| is_tinted(y)).unwrap();
        off.push((start + top) as f64 - hills(x as f64));
    }
    let off = off.iter().sum::<f64>() / off.len() as f64;
    assert!(
        off.abs() < 6.0,
        "the tint starts {off:.1} points below the hills"
    );

    let is_sky = |place: &usize| {
        let [x, y] = [left + place % picture.width, top + place / picture.width];
        (y as f64) < hills(x as f64)
    };
    let sky = (0..picture.light.len()).filter(is_sky).count();
    let sky = sky as f64 / picture.light.len() as f64;
    let part_of_sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    assert!(
        (part_of_sky - sky).abs() < 0.01,
        "{part_of_sky:.3} of the picture is sky, and it should be {sky:.3}"
    );
}

/// Whether a place, counted without the movement of the camera, is in all frames.
fn is_in_all_frames(night: &MadeUpSequence, place: (f64, f64)) -> bool {
    let [right, bottom] = [WIDTH, HEIGHT].map(|size| f64::from(size) - 1.0);
    (0..night.frames).all(|frame| {
        let (x, y) = night.seen_at(place, frame);
        x >= -0.5 && y >= -0.5 && x <= right + 0.5 && y <= bottom + 0.5
    })
}

#[test]
fn the_picture_is_the_part_that_all_frames_share() {
    let mut night = night();
    night.camera_turns = vec![
        drift([0, 20], [1.0, 0.0, 0.3], 0.6),
        bump(28, [0.0, 1.0, 0.0], 1.2),
        bump(33, [0.2, 0.3, 1.0], 0.8),
    ];

    let stacked = stack(&night);

    // Which frame the others are turned back to is up to the engine, so the made-up night starts there too.
    let far = stacked.moved_pixels();
    let usual = far.iter().position(|&far| far == 0.0).unwrap() as u32;
    let [left, top] = stacked.corner().map(|side| side as f64);
    let (width, height) = (
        stacked.picture.width as f64,
        stacked.picture.height() as f64,
    );
    let (right, bottom) = (left + width - 1.0, top + height - 1.0);
    let is_shared = |x: f64, y: f64| is_in_all_frames(&night, night.unturned((x, y), usual));
    let along = |step: u32| f64::from(step) / 20.0;
    for step in 0..=20 {
        let (x, y) = (
            left + along(step) * (width - 1.0),
            top + along(step) * (height - 1.0),
        );
        for (x, y) in [
            (x, top + 0.5),
            (x, bottom - 0.5),
            (left + 0.5, y),
            (right - 0.5, y),
        ] {
            assert!(is_shared(x, y), "{x}, {y} isn't in all frames");
        }
    }
    // It isn't cut off further than needed: two points further out, some frame doesn't show a part of the side.
    for (name, [from, to]) in [
        ("left", [(left - 2.0, top), (left - 2.0, bottom)]),
        ("right", [(right + 2.0, top), (right + 2.0, bottom)]),
        ("upper", [(left, top - 2.0), (right, top - 2.0)]),
        ("lower", [(left, bottom + 2.0), (right, bottom + 2.0)]),
    ] {
        let is_whole = (0..=20).map(along).all(|part| {
            let between = |from: f64, to: f64| from + part * (to - from);
            is_shared(between(from.0, to.0), between(from.1, to.1))
        });
        assert!(!is_whole, "more could be shown at the {name} edge");
    }
}

#[test]
fn frames_that_hardly_moved_stay_as_they_are() {
    let mut night = night();
    // A third of a pixel, and later a real bump.
    night.camera_turns = vec![
        bump(8, [0.4, 1.0, 0.3], 0.018),
        bump(32, [0.4, 1.0, 0.3], 0.5),
    ];
    let hardly = moved(&night, 7, 8);
    assert!(hardly > 0.25 && hardly < 0.4, "{hardly}");

    let stacked = stack(&night);

    let straightened = &stacked.report["camera_movement"]["straightened"];
    let straightened: Vec<String> = serde_json::from_value(straightened.clone()).unwrap();
    let expected: Vec<_> = (33..=40)
        .map(|frame| format!("frame-{frame:04}.tif"))
        .collect();
    assert_eq!(straightened, expected);
    let moves = stacked.moves();
    assert_eq!(moves.len(), 1, "{moves:?}");
}

/// Less than a pixel is usually not listed. But these frames are straightened and the edge is cut off, so the report has to
/// say why.
#[test]
fn a_small_movement_that_is_straightened_out_is_reported_too() {
    let small_bump = bump(28, [0.4, 1.0, 0.3], 0.045);
    // If it took longer, a frame in the middle of it would be close enough to all others.
    let small_drift = drift([18, 21], [0.4, 1.0, 0.3], 0.047);
    for (turn, kind) in [(small_bump, "bump"), (small_drift, "drift")] {
        let mut night = night();
        night.camera_turns = vec![turn];
        let expected = moved(&night, 0, 39);
        assert!((0.7..0.95).contains(&expected), "{kind}: {expected}");

        let stacked = stack(&night);

        let straightened = &stacked.report["camera_movement"]["straightened"];
        assert!(!straightened.as_array().unwrap().is_empty(), "{kind}");
        let moves = stacked.moves();
        assert_eq!(moves.len(), 1, "{kind}: {moves:?}");
        assert_eq!(moves[0].kind, kind);
        let off = moves[0].pixels - expected;
        assert!(off.abs() < 0.25, "{kind}: off by {off:.2} pixels");
        if kind == "bump" {
            assert_eq!(moves[0].between, ["frame-0028.tif", "frame-0029.tif"]);
        }
        assert!(stacked.said.contains("The camera "), "{}", stacked.said);
    }
}

#[test]
fn a_camera_that_moves_back_is_followed_both_ways() {
    let steady = stack(&night());
    let mut night = night();
    night.camera_turns = vec![
        bump(20, [1.0, 0.5, 0.0], 0.4),
        bump(23, [1.0, 0.5, 0.0], -0.4),
    ];

    let stacked = stack(&night);

    let moves = stacked.moves();
    let between: Vec<_> = moves.iter().map(|one| one.between[1].as_str()).collect();
    assert_eq!(between, ["frame-0021.tif", "frame-0024.tif"], "{moves:?}");
    assert!(moves.iter().all(|one| one.kind == "bump"), "{moves:?}");
    for (name, part, most) in HARDLY_ANY {
        let apart = difference(&stacked, &steady, part);
        assert!(apart.iter().all(|&apart| apart < most), "{name}: {apart:?}");
    }
}

/// A torch lights up the land in some frames, and clouds hide a part of the stars, or all of them.
fn weather(night: &mut MadeUpSequence) {
    let clouds = |frames, cover| Clouds {
        frames,
        cover,
        light: [0.03, 0.025, 0.02],
    };
    night.clouds = vec![clouds(9..15, 0.5), clouds(15..18, 1.0)];
    night.lit_frames = vec![0, 5, 6, 16, 24, 30, 39];
}

/// A plain stack keeps what the photos show, unless somebody wants to compare it with a finished one point by point.
#[test]
fn a_plain_stack_is_only_straightened_if_asked() {
    let mut night = night();
    night.camera_turns = vec![bump(28, [0.4, 1.0, 0.3], 0.5)];

    let [plain, straightened, finished] = [&["--plain"][..], &["--plain", "--straighten"], &[]]
        .map(|options| stack_with(options, "2", "processor", &night, FileType::Tiff16));

    assert!(plain.report["camera_movement"].is_null());
    assert!(!plain.said.contains(NOBODY_CAN_TELL), "{}", plain.said);
    assert_eq!(plain.picture.light.len(), (WIDTH * HEIGHT) as usize);
    let movement = &finished.report["camera_movement"];
    assert!(movement["cropped_to"].is_object(), "{movement}");
    assert_eq!(&straightened.report["camera_movement"], movement);
    let sizes = [&straightened, &finished].map(|stacked| stacked.picture.light.len());
    assert_eq!(sizes[0], sizes[1]);
    // The post in front of the hills is where it was in the first frame.
    let post = [600, 330, 700, 430];
    let steady = stack_with(
        &["--plain"],
        "2",
        "processor",
        &self::night(),
        FileType::Tiff16,
    );
    let [bumped, turned_back] =
        [&plain, &straightened].map(|stacked| difference(stacked, &steady, post));
    assert!(
        (0..3).all(|colour| turned_back[colour] < 0.5 * bumped[colour]),
        "{turned_back:.3?} and not {bumped:.3?}"
    );
}

/// Whoever asks for it has to know that nothing came of it.
#[test]
fn a_plain_stack_says_if_it_cant_be_straightened() {
    let mut night = night();
    night.frames = 2;

    let [plain, asked] = [&["--plain"][..], &["--plain", "--straighten"]]
        .map(|options| stack_with(options, "2", "processor", &night, FileType::Tiff16).said);

    assert!(!plain.contains(NOBODY_CAN_TELL), "{plain}");
    assert!(asked.contains(NOBODY_CAN_TELL), "{asked}");
}

#[test]
fn light_on_the_land_and_clouds_are_no_movement() {
    let mut night = night();
    weather(&mut night);

    let stacked = stack(&night);

    assert!(stacked.moves().is_empty(), "{:?}", stacked.moves());
    let movement = &stacked.report["camera_movement"];
    assert!(movement["cropped_to"].is_null(), "{movement}");
}

/// Rocks in the moonlight. Their shadows turn slowly, and rocks, ground and skyline stand still.
fn moonlight(rocks: u32, shadows: f64) -> PaintedLand {
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.024, 0.022, 0.018], 2.0, |x, y| hills(x) - y);
    land.roughen(0.15, 9.0, &mut Random::new(5));
    let mut random = Random::new(77);
    for _ in 0..rocks {
        let foot = (random.between(0.0, 900.0), random.between(470.0, 595.0));
        let size = random.between(4.0, 10.0);
        land.paint([0.035, 0.032, 0.026], 2.0, |x, y| {
            (x - foot.0).hypot((y - foot.1 + 0.6 * size) / 1.2) - size
        });
        land.shadows.push(Shadow {
            foot,
            degrees: 30.0,
            degrees_per_frame: 0.5,
            length: shadows,
            width: 1.3 * size,
            leaves: 0.4,
        });
    }
    land
}

#[test]
fn shadows_that_turn_with_the_moon_are_no_movement() {
    for (rocks, length) in [(60, 40.0), (60, 80.0)] {
        let mut night = night();
        night.painted_land = Some(moonlight(rocks, length));

        let stacked = stack(&night);

        let far = stacked.moved_pixels();
        assert!(
            far.iter().all(|&far| far < 0.3),
            "{rocks} rocks, {length} px: {far:.2?}"
        );
        assert!(stacked.moves().is_empty(), "{:?}", stacked.moves());
    }
}

/// In the headlights the land is brighter than the sky, and otherwise darker. With hardly any relief on it, its edge then
/// looks as if it was somewhere else, always at the same place. The stars know better.
#[test]
fn headlights_that_turn_the_edge_of_the_land_around_are_no_movement() {
    let mut random = Random::new(25);
    let mut night = night();
    night.frames = 24;
    night.sky = [0.010, 0.012, 0.020];
    night.dusk = Some(Dusk {
        light: [0.15, 0.18, 0.30],
        halves_after: 1.3,
    });
    night.camera.noise = 15.0;
    night.camera.noise_of_light = 20_000.0;
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    let waves = [40.0, 18.0, 7.0]
        .map(|length| (length * random.between(0.7, 1.4), random.between(0.0, 6.0)));
    land.paint([0.0055, 0.0066, 0.011], 1.0, |x, y| {
        let heights = [10.0, 5.0, 3.0].iter().zip(waves);
        let ridge = heights.map(|(height, (length, start))| height * (x / length + start).sin());
        440.0 + ridge.sum::<f64>() - y
    });
    land.roughen(0.04, 20.0, &mut random);
    land.lights.push(LightOnLand {
        frames: (0..24).filter(|_| random.happens(0.55)).collect(),
        place: (0.0, 0.0),
        reach: 1e6,
        light: [0.03, 0.036, 0.06],
    });
    night.painted_land = Some(land);

    let stacked = stack_on("processor", &night, FileType::Raw);

    // It may also say that nobody can tell.
    let straightened = &stacked.report["camera_movement"]["straightened"];
    let straightened = straightened.as_array().map_or(0, Vec::len);
    assert_eq!(straightened, 0, "{:?}", stacked.moves());
    let size = (stacked.picture.width, stacked.picture.height());
    assert_eq!(size, (WIDTH as usize, HEIGHT as usize));
}

#[test]
fn a_bump_is_found_in_spite_of_light_on_the_land_and_clouds() {
    // Between clear frames, right after the land was lit, and while clouds hide all stars.
    for before in [28, 7, 17] {
        let mut night = night();
        weather(&mut night);
        night.camera_turns = vec![bump(before, [0.4, 1.0, 0.3], 0.5)];
        let expected = moved(&night, before - 1, before);

        let moves = stack(&night).moves();

        assert_eq!(moves.len(), 1, "before {before}: {moves:?}");
        let frame = format!("frame-{:04}.tif", before + 1);
        assert_eq!(moves[0].between[1], frame, "{moves:?}");
        let pixels = moves[0].pixels;
        assert!(
            (pixels - expected).abs() < 0.4,
            "before {before}, it moved by {expected}, and not by {pixels}"
        );
    }
}

/// In noisy photos, the land shows only to about half a pixel where the camera was.
fn noisy_night(relief: f64, noise: f64, random: &mut Random) -> MadeUpSequence {
    let mut night = night();
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.012, 0.011, 0.009], 2.0, |x, y| hills(x) - y);
    land.roughen(relief, 9.0, random);
    night.painted_land = Some(land);
    night.camera.noise = noise;
    night.camera.noise_of_light = 20_000.0;
    night
}

/// If one frame is turned back and the next one isn't, all trails have a step there, which the camera never made.
#[test]
fn no_frame_is_left_behind_because_the_land_is_noisy() {
    let mut night = noisy_night(0.1, 60.0, &mut Random::new(5));
    night.camera_turns = vec![drift([0, 39], [1.0, 0.1, -0.2], 0.35)];

    let stacked = stack_on("processor", &night, FileType::Raw);

    let far = stacked.moved_pixels();
    let steady = far.iter().position(|&far| far == 0.0).unwrap();
    let straightened = &stacked.report["camera_movement"]["straightened"];
    let straightened: Vec<String> = serde_json::from_value(straightened.clone()).unwrap();
    for frame in 0..40 {
        let moved = moved(&night, steady as u32, frame);
        let is_straightened = straightened.contains(&format!("frame-{:04}.dng", frame + 1));
        // It only knows how far to about half a pixel.
        assert!(
            is_straightened || moved < 1.0,
            "frame {frame} moved by {moved:.2} pixels and stays: {far:.2?}"
        );
    }
}

#[test]
fn a_camera_that_stands_still_doesnt_seem_to_move_because_the_land_is_noisy() {
    let night = noisy_night(0.2, 120.0, &mut Random::new(8));

    let stacked = stack_on("processor", &night, FileType::Raw);

    // It seems to have moved by more than half a pixel, but not by more than the engine may be mistaken.
    let far = stacked.moved_pixels();
    assert!(far.iter().any(|&far| far > 0.5), "{far:.2?}");
    let movement = &stacked.report["camera_movement"];
    assert_eq!(movement["straightened"].as_array().unwrap().len(), 0);
    assert!(movement["cropped_to"].is_null(), "{movement}");
    assert!(stacked.moves().is_empty(), "{:?}", stacked.moves());
}

/// How much a picture differs from another one, wherever both show the same place.
fn difference_everywhere(stacked: &Stacked, steady: &Stacked) -> [f64; 3] {
    const EDGE: usize = 24;
    let (width, height) = (steady.picture.width, steady.picture.height());
    difference(stacked, steady, [EDGE, EDGE, width - EDGE, height - EDGE])
}

/// The glow of the night sky comes from frames before and after the bump. If the land isn't at the same place in all of them,
/// some of its darkness gets into the sky, and a band along the skyline has the wrong light.
#[test]
fn after_a_large_bump_the_sky_above_the_land_has_the_right_light() {
    let mut night = night();
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint([0.002; 3], 2.0, |x, y| hills(x) - y);
    land.roughen(0.5, 9.0, &mut Random::new(5));
    night.painted_land = Some(land);
    // The other frames are straightened to those after the bump, so both pictures show the same.
    let [early, late] = [1, 20].map(|before| {
        night.camera_turns = vec![bump(before, [1.0, 0.0, 0.0], 5.0)];
        stack(&night)
    });

    let skyline = |x: f64| night.seen_at((x, hills(x)), 39).1 as usize;
    // The light of a column of sky right above the land, and the middle one of all, because trails end in some of them.
    let sky = |stacked: &Stacked, x: usize, colour: usize| {
        let [cut_left, cut_top] = stacked.corner();
        let rows = skyline(x as f64) - 10..skyline(x as f64) - 4;
        let light = rows.map(|y| stacked.picture.at(x - cut_left, y - cut_top)[colour]);
        light.sum::<f64>()
    };
    for colour in 0..3 {
        let times = (40..840).map(|x| sky(&late, x, colour) / sky(&early, x, colour));
        let mut times: Vec<_> = times.collect();
        times.sort_by(f64::total_cmp);
        let middle = times[times.len() / 2];
        println!("colour {colour}: {middle:.3} times as bright");
        assert!((middle - 1.0).abs() < 0.03, "colour {colour}: {middle:.3}");
    }
}

/// The camera stands upright, and its photos are RAW files.
#[test]
fn raw_photos_are_turned_back_as_they_were_taken() {
    for (mosaic, turned) in [
        (Mosaic::Bayer, Turned::Left),
        (Mosaic::XTrans, Turned::Right),
    ] {
        let mut night = night();
        night.camera = Camera {
            mosaic,
            turned: vec![turned],
            noise: 4.0,
            ..Default::default()
        };
        let steady = stack_on("processor", &night, FileType::Raw);
        night.camera_turns = vec![bump(28, [0.4, 1.0, 0.3], 0.5)];

        let stacked = stack_on("processor", &night, FileType::Raw);

        assert_eq!(stacked.moves().len(), 1, "{:?}", stacked.moves());
        let picture = &stacked.picture;
        assert!(picture.height() > picture.width);
        let apart = difference_everywhere(&stacked, &steady);
        println!("{mosaic:?}: {apart:.3?}");
        assert!(
            apart.iter().all(|&apart| apart < 0.05),
            "{mosaic:?}: {apart:?}"
        );
    }
}

/// At dusk, only what looks like a star counts. It has to be found where the straightened frame shows it, or the trails
/// break at the end of each frame.
#[test]
fn trails_at_dusk_stay_whole_after_a_bump_up_or_down() {
    let mut night = night();
    night.camera.noise = 10.0;
    night.camera.noise_of_light = 10_000.0;
    night.dusk = Some(Dusk {
        light: [0.3, 0.36, 0.6],
        halves_after: 4.0,
    });
    let steady = stack_on("processor", &night, FileType::Raw);
    // About eight pixels, and back again.
    let tilt = [1.0, 0.0, 0.0];
    night.camera_turns = vec![bump(2, tilt, 1.07), bump(9, tilt, -1.07)];

    let stacked = stack_on("processor", &night, FileType::Raw);

    assert_eq!(stacked.moves().len(), 2, "{:?}", stacked.moves());
    let [cut_left, cut_top] = stacked.corner();
    let (mut bright, mut lost) = ([0; 3], [0; 3]);
    let [left, top, right, bottom] = SKY;
    for (x, y) in (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))) {
        let trail = steady.picture.at(x, y);
        let straightened = stacked.picture.at(x - cut_left, y - cut_top);
        for colour in 0..3 {
            let is_bright = trail[colour] > 0.1;
            bright[colour] += u32::from(is_bright);
            lost[colour] += u32::from(is_bright && straightened[colour] < 0.5 * trail[colour]);
        }
    }
    println!("lost {lost:?} of {bright:?}");
    for (lost, bright) in lost.into_iter().zip(bright) {
        assert!(bright > 1_000, "only {bright} points of bright trails");
        assert!(100 * lost < bright, "{lost} of {bright} points are gone");
    }
}

#[test]
fn the_graphics_card_and_the_processor_turn_frames_back_the_same_way() {
    if !hardware::has_graphics_card() {
        return;
    }
    for (file_type, turned) in [
        (FileType::Tiff16, Turned::No),
        (FileType::Raw, Turned::Left),
    ] {
        let mut night = night();
        night.camera.turned = vec![turned];
        night.camera_turns = vec![
            drift([0, 25], [1.0, 0.1, -0.2], 0.4),
            bump(28, [0.4, 1.0, 0.3], 0.5),
        ];

        let [card, processor] = ["graphics-card", "processor"].map(|on| {
            let stacked = stack_on(on, &night, file_type);
            let moves = stacked.moves();
            assert_eq!(moves.len(), 2, "on the {on}: {moves:?}");
            stacked.picture
        });

        assert_eq!(card.width, processor.width);
        assert_eq!(card.light.len(), processor.light.len());
        // Both round a little differently, and nobody could see that.
        let differs = |(card, processor): (&[f64; 3], &[f64; 3])| {
            (0..3).any(|colour| (card[colour] - processor[colour]).abs() > 2e-4)
        };
        let points = card.light.len();
        let far_off = card.light.iter().zip(&processor.light);
        let far_off = far_off.filter(|&points| differs(points)).count();
        assert!(
            far_off * 10_000 <= points,
            "{far_off} of {points} points differ"
        );
    }
}

#[test]
fn the_number_of_threads_changes_nothing_after_the_camera_moved() {
    let mut night = night();
    night.camera.noise = 4.0;
    night.camera_turns = vec![
        drift([0, 25], [1.0, 0.1, -0.2], 0.4),
        bump(28, [0.4, 1.0, 0.3], 0.5),
    ];

    let [one, seven] =
        ["1", "7"].map(|threads| stack_with_threads(threads, "processor", &night, FileType::Raw));

    assert!(!one.moves().is_empty());
    assert_eq!(
        one.report["camera_movement"],
        seven.report["camera_movement"]
    );
    assert!(one.picture.light == seven.picture.light);
}
