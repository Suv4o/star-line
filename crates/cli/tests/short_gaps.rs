//! Checks that trails go on evenly from one frame to the next, although the camera recorded nothing in between.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;

use image::{ImageBuffer, Rgb};
use made_up_sequences::{
    Camera, Details, FileType, Foreground, Lamp, Lens, MadeUpSequence, Mosaic, Star, Turned, View,
    Wall,
};
use serde_json::Value;
use tempfile::TempDir;

mod command;
#[path = "short_gaps/gap_nights.rs"]
mod gap_nights;
mod random_nights;
mod srgb;

use srgb::to_light;

/// The linear light of a picture, row by row from the top left.
#[derive(Clone)]
struct Light {
    width: usize,
    height: usize,
    points: Vec<[f64; 3]>,
}

impl Light {
    /// The light at a place, blended from the four points around it. `None` near the edge and outside.
    fn at(&self, [x, y]: [f64; 2]) -> Option<[f64; 3]> {
        let is_inside =
            x >= 1.0 && y >= 1.0 && x < self.width as f64 - 2.0 && y < self.height as f64 - 2.0;
        let blend = |a: [f64; 3], b: [f64; 3], share: f64| {
            std::array::from_fn(|colour| a[colour] + share * (b[colour] - a[colour]))
        };
        is_inside.then(|| {
            let row = |row: usize| {
                let first = row * self.width + x as usize;
                blend(self.points[first], self.points[first + 1], x.fract())
            };
            blend(row(y as usize), row(y as usize + 1), y.fract())
        })
    }
}

/// Stacks the photos in a folder. Returns the picture and the report.
#[track_caller]
fn stack_folder(options: &[&str], photos: &Path) -> (Light, Value) {
    let out = tempfile::tempdir().unwrap();
    let output = Command::new(command::path())
        .args(["stack", "--on", "processor"])
        .args(options)
        .arg(photos)
        .arg("--out")
        .arg(out.path())
        .output()
        .unwrap();
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    let report = fs::read(out.path().join("report.json")).unwrap();
    let picture = read_picture(&out.path().join("stack.tif"));
    (picture, serde_json::from_slice(&report).unwrap())
}

fn read_picture(file: &Path) -> Light {
    let picture: ImageBuffer<Rgb<u16>, _> = image::open(file).unwrap().into_rgb16();
    Light {
        width: picture.width() as usize,
        height: picture.height() as usize,
        points: (picture.pixels())
            .map(|point| point.0.map(to_light))
            .collect(),
    }
}

#[track_caller]
fn stack(options: &[&str], night: &MadeUpSequence, file_type: FileType) -> (Light, Value) {
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path(), file_type).unwrap();
    stack_folder(options, photos.path())
}

/// A star moves by 7 to 8 pixels in each frame, and by half a pixel between two. A full-frame camera with 36 megapixels,
/// a 17 mm lens and 30 seconds for each frame does the same.
fn wide_angle() -> MadeUpSequence {
    MadeUpSequence {
        exposure_seconds: 180.0,
        dead_seconds: 13.0,
        foreground: None,
        ..MadeUpSequence::of_few_stars()
    }
}

/// A star moves by about 43 pixels in each frame, and by 3 between two, as through a 95 mm lens.
fn long_lens() -> MadeUpSequence {
    let wide = MadeUpSequence::of_a_whole_sky();
    let view = wide.view.unwrap();
    MadeUpSequence {
        view: Some(View {
            north_pole: [0.9, -0.35, 0.25],
            lens: Lens {
                focal_length: 5000.0,
                ..view.lens
            },
        }),
        stars: Star::all_over_the_sky(20_000, 0.2, 1),
        frames: 12,
        exposure_seconds: 118.0,
        dead_seconds: 8.7,
        ..wide
    }
}

fn noisy_camera() -> Camera {
    Camera {
        noise: 60.0,
        noise_of_light: 10_000.0,
        ..Camera::default()
    }
}

/// The brightest light of a night if a frame had been taken at every moment.
fn without_any_gap(night: &MadeUpSequence) -> Light {
    const THREADS: usize = 8;
    let every_moment = night.at_every_moment();
    let numbers: Vec<_> = (0..every_moment.frames).collect();
    let kept = thread::scope(|scope| {
        let parts = numbers.chunks(numbers.len().div_ceil(THREADS));
        let parts: Vec<_> = parts
            .map(|part| {
                let light = |frame: &u32| every_moment.light(*frame);
                scope.spawn(move || part.iter().map(light).reduce(brightest).unwrap())
            })
            .collect();
        (parts.into_iter().map(|part| part.join().unwrap())).reduce(brightest)
    });
    Light {
        width: night.width as usize,
        height: night.height as usize,
        points: kept.unwrap(),
    }
}

/// At each point, the light of the picture that is brighter there. The stars have only one colour each, so all three
/// colours are brighter in the same one.
fn brightest(mut kept: Vec<[f64; 3]>, other: Vec<[f64; 3]>) -> Vec<[f64; 3]> {
    for (kept, other) in kept.iter_mut().zip(other) {
        if other[1] > kept[1] {
            *kept = other;
        }
    }
    kept
}

/// The light beside a star's trail, without the sky's: so many pixels `away` from where the star is at a moment, on a line
/// across the trail.
fn light_of_trail(
    night: &MadeUpSequence,
    picture: &Light,
    star: &Star,
    seconds: f64,
    away: f64,
) -> Option<[f64; 3]> {
    let [(x, y), (later_x, later_y)] =
        [seconds, seconds + 1.0].map(|seconds| night.star_position(star, seconds));
    let (ahead_x, ahead_y) = (later_x - x, later_y - y);
    let away = away / ahead_x.hypot(ahead_y);
    let light = picture.at([x - away * ahead_y, y + away * ahead_x])?;
    Some(std::array::from_fn(|colour| {
        light[colour] - night.sky[colour]
    }))
}

/// How bright a trail is at the places where a star was at some moments, compared with one without any gap.
struct Compared {
    star: Star,
    seconds: f64,
    /// The light of the trail without any gap.
    expected: [f64; 3],
    /// For each colour. 1 is as bright.
    shares: [f64; 3],
}

/// Follows every trail that is bright and has no other one next to it, from the middle of the first frame to the middle
/// of the last. `moments` chooses among the times, which are in seconds after the first frame starts.
fn compare(
    night: &MadeUpSequence,
    picture: &Light,
    expected: &Light,
    moments: impl Fn(f64) -> bool,
) -> Vec<Compared> {
    /// Fainter trails fade into the sky.
    const LEAST: f64 = 0.05;
    let (first, last) = (night.middle(0), night.middle(night.frames - 1));
    let step_seconds = night.exposure_seconds / 40.0; // about a pixel at most
    let steps = ((last - first) / step_seconds) as usize;
    // Where a star is outside the picture in one of the two frames, nothing closes the gap.
    let reach = night.exposure_seconds / 2.0 + night.dead_seconds;
    let mut compared = Vec::new();
    for star in &night.stars {
        for step in 0..=steps {
            let seconds = first + step_seconds * step as f64;
            let of_trail =
                |light: &Light, away: f64| light_of_trail(night, light, star, seconds, away);
            let Some(right) = of_trail(expected, 0.0) else {
                continue;
            };
            let is_alone = [-9.0, -7.0, -5.0, 5.0, 7.0, 9.0].into_iter().all(|away| {
                // one colour: this only finds out whether another trail is near.
                of_trail(expected, away).is_some_and(|light| light[1] < 0.03 * right[1])
            });
            let stays_inside = [-reach, reach].into_iter().all(|away| {
                let (x, y) = night.star_position(star, seconds + away);
                (2.0..f64::from(night.width) - 3.0).contains(&x)
                    && (2.0..f64::from(night.height) - 3.0).contains(&y)
            });
            // one colour: this only finds out whether a brighter trail, which is followed by itself, covers this one.
            let is_covered = right[1] > 1.3 * star.colour[1];
            let is_bright = right[1] >= LEAST;
            if !is_bright || is_covered || !is_alone || !stays_inside || !moments(seconds) {
                continue;
            }
            let light = of_trail(picture, 0.0).unwrap();
            compared.push(Compared {
                star: star.clone(),
                seconds,
                expected: right,
                shares: std::array::from_fn(|colour| light[colour] / right[colour]),
            });
        }
    }
    compared
}

impl Compared {
    /// How far a moment is from the middle of a gap: 0 there, and 0.5 in the middle of a frame.
    fn away_from_join(&self, night: &MadeUpSequence) -> f64 {
        let from_start_to_start = night.exposure_seconds + night.dead_seconds;
        let part = (self.seconds - night.middle(0)) / from_start_to_start;
        (part.fract() - 0.5).abs()
    }
}

/// How far a star moves in one frame, in pixels.
fn piece_of_trail(night: &MadeUpSequence, Compared { star, seconds, .. }: &Compared) -> f64 {
    let [start, end] =
        [-0.5, 0.5].map(|half| night.star_position(star, seconds + half * night.exposure_seconds));
    (end.0 - start.0).hypot(end.1 - start.1)
}

/// In a closed gap, the darker one of two frames counts, so noise makes the joins a little darker than the frames. With less
/// room, that alone would fail. With more, it wouldn't show when noise decides which gaps are closed.
const DARKER_WITH_NOISE: f64 = 0.15;

/// How bright the trails are where they are darkest. A twentieth of the places is darker still, which can be noise.
fn darkest_twentieth(shares: impl Iterator<Item = f64>) -> f64 {
    part_from_below(shares, 0.05)
}

/// The value that so large a part of all others is below.
fn part_from_below(values: impl Iterator<Item = f64>, part: f64) -> f64 {
    let mut values: Vec<_> = values.collect();
    values.sort_by(f64::total_cmp);
    values[(values.len() as f64 * part) as usize]
}

/// The spec's limit: at least 90% of the trail's brightness, in every colour.
#[track_caller]
fn assert_no_gaps(night: &MadeUpSequence, compared: &[Compared]) {
    assert_as_bright(night, compared, 0.9);
}

#[track_caller]
fn assert_as_bright(night: &MadeUpSequence, compared: &[Compared], least: f64) {
    /// Close to the pole, a star hardly gets anywhere in a frame. Then even the middle of a frame has less light than a
    /// trail without any gap.
    const MOVES: f64 = 5.0;
    let mut checked = 0;
    for one in compared
        .iter()
        .filter(|one| piece_of_trail(night, one) > MOVES)
    {
        let Compared {
            star,
            seconds,
            shares,
            ..
        } = one;
        assert!(
            shares.iter().all(|share| (least..1.05).contains(share)),
            "after {seconds} s, {star:?} is {shares:.2?} times as bright as it should be"
        );
        checked += 1;
    }
    assert!(checked > 1000, "only {checked} places to check");
}

#[test]
fn trails_are_as_bright_between_two_frames_as_in_them() {
    let night = wide_angle();

    let (picture, _) = stack(&[], &night, FileType::Tiff16);

    assert_no_gaps(
        &night,
        &compare(&night, &picture, &without_any_gap(&night), |_| true),
    );
}

/// Through a long lens, stars move much further, and the gaps are wider than the stars. In the middle of the widest ones,
/// neither frame shows anything of the star.
#[test]
fn trails_through_a_long_lens_have_no_gaps_either() {
    let exposure_is_known = [long_lens().dead_seconds, 16.5, 40.0].map(|dead| (dead, true));
    // Nobody knows how wide the gaps are then, but usual ones are closed.
    for (dead_seconds, exposure_is_known) in exposure_is_known.into_iter().chain([(3.0, false)]) {
        println!("{dead_seconds} s between two frames");
        let night = MadeUpSequence {
            dead_seconds,
            ..long_lens()
        };
        let photos = tempfile::tempdir().unwrap();
        let change = |_, details: &mut Details| {
            details.exposure_seconds = details.exposure_seconds.filter(|_| exposure_is_known);
        };
        (night.write_with(photos.path(), FileType::Tiff16, change)).unwrap();

        let (picture, _) = stack_folder(&[], photos.path());

        assert_no_gaps(
            &night,
            &compare(&night, &picture, &without_any_gap(&night), |_| true),
        );
    }
}

/// Noise makes some places of every trail darker. In the middle of a wide gap, there is nothing but noise in either frame,
/// and it can't be what decides whether the gap is closed there.
#[test]
fn noise_leaves_no_holes_in_wide_gaps() {
    for dead_seconds in [16.5, 40.0] {
        let night = MadeUpSequence {
            dead_seconds,
            camera: noisy_camera(),
            ..long_lens()
        };

        let (picture, _) = stack(&[], &night, FileType::Raw);

        let mut compared = compare(&night, &picture, &without_any_gap(&night), |_| true);
        compared.retain(|one| piece_of_trail(&night, one) > 5.0);
        let darkest_twentieth = |is_there: &dyn Fn(f64) -> bool| {
            let there = compared.iter();
            let there: Vec<_> = there
                .filter(|one| is_there(one.away_from_join(&night)))
                .map(|one| one.shares.into_iter().fold(f64::MAX, f64::min))
                .collect();
            assert!(there.len() > 100, "only {} places", there.len());
            darkest_twentieth(there.into_iter())
        };
        let joins = darkest_twentieth(&|away| away < 0.05);
        let frames = darkest_twentieth(&|away| away > 0.3);
        assert!(
            joins > frames - DARKER_WITH_NOISE,
            "with {dead_seconds} s between two frames, the darkest joins are {joins:.2} times as bright as they should \
             be, and the darkest places in the frames {frames:.2} times"
        );
    }
}

/// A photo from a turned camera is turned upright after it is stacked.
#[test]
fn trails_have_no_gaps_in_turned_photos_either() {
    let truth = without_any_gap(&wide_angle());
    for turned in [Turned::Left, Turned::Right, Turned::UpsideDown] {
        let night = MadeUpSequence {
            camera: Camera {
                turned: vec![turned],
                mosaic: Mosaic::AllColours,
                ..Camera::default()
            },
            ..wide_angle()
        };

        let (upright, _) = stack(&[], &night, FileType::Raw);

        let (width, height) = (night.width as usize, night.height as usize);
        let places = (0..width * height).map(|place| (place % width, place / width));
        let picture = Light {
            width,
            height,
            points: places
                .map(|(x, y)| {
                    let (x, y) = match turned {
                        Turned::No => (x, y),
                        Turned::Left => (y, width - 1 - x),
                        Turned::Right => (height - 1 - y, x),
                        Turned::UpsideDown => (width - 1 - x, height - 1 - y),
                    };
                    upright.points[y * upright.width + x]
                })
                .collect(),
        };
        assert_no_gaps(&night, &compare(&night, &picture, &truth, |_| true));
    }
}

/// A star that passes behind a branch is on one side of it in the frame before a gap and on the other side in the frame after
/// it. Both frames show it, but nothing of it on the branch.
#[test]
fn no_trail_runs_in_front_of_a_branch() {
    const WIDTH: u32 = 2;
    let upright = (100..1100).step_by(80).map(|x| Wall {
        columns: x..x + WIDTH,
        rows: 40..560,
        hole: None,
    });
    let level = (80..560).step_by(80).map(|y| Wall {
        columns: 60..1140,
        rows: y..y + WIDTH,
        hole: None,
    });
    let walls: Vec<_> = upright.chain(level).collect();
    let through_a_long_lens = |dead_seconds| MadeUpSequence {
        dead_seconds,
        ..long_lens()
    };
    // How bright the branches are next to the sky, and whether the photos say how long they were exposed.
    for (what, night, bright, exposure_is_known) in [
        ("a wide angle", wide_angle(), 0.35, true),
        ("narrow gaps and pale branches", wide_angle(), 0.9, true),
        ("no exposure times", wide_angle(), 0.35, false),
        (
            "no exposure times and pale branches",
            long_lens(),
            0.9,
            false,
        ),
        ("wide gaps", through_a_long_lens(16.5), 0.6, true),
        (
            "wide gaps and lit branches",
            through_a_long_lens(16.5),
            2.2,
            true,
        ),
        ("the widest gaps", through_a_long_lens(40.0), 0.35, true),
    ] {
        let land = night.sky.map(|light| bright * light);
        let night = MadeUpSequence {
            foreground: Some(Foreground {
                top: 640,
                light: land,
                rocks: 0.0,
            }),
            walls: walls.clone(),
            camera: noisy_camera(),
            ..night
        };
        let photos = tempfile::tempdir().unwrap();
        let change = |_, details: &mut Details| {
            details.exposure_seconds = details.exposure_seconds.filter(|_| exposure_is_known);
        };
        (night.write_with(photos.path(), FileType::Raw, change)).unwrap();

        let (picture, _) = stack_folder(&[], photos.path());

        let truth = without_any_gap(&MadeUpSequence {
            walls: Vec::new(),
            ..night.clone()
        });
        let (mut behind, mut in_front) = ([0.0; 3], [0.0; 3]);
        for (number, (light, star)) in picture.points.iter().zip(&truth.points).enumerate() {
            let (x, y) = (
                (number % picture.width) as u32,
                (number / picture.width) as u32,
            );
            // Only where a bright trail passes.
            if star[1] > 0.1 && night.walls.iter().any(|wall| wall.is_at(x, y)) {
                for colour in 0..3 {
                    behind[colour] += star[colour] - night.sky[colour];
                    in_front[colour] += light[colour] - land[colour];
                }
            }
        }
        let shares: [f64; 3] = std::array::from_fn(|colour| in_front[colour] / behind[colour]);
        assert!(behind[1] > 5.0, "hardly any trail passes behind a branch");
        // The brightest of some frames with noise is a little brighter than the branch itself, so less would fail without
        // any light of a trail. With more, it wouldn't show when photos without exposure times are turned too far.
        assert!(
            shares.iter().all(|share| *share < 0.025),
            "{what}: {shares:.3?} of the light of trails is in front of branches"
        );
    }
}

/// Nobody recorded what is in a long gap, so it stays open until the photographer asks for it to be filled.
#[test]
fn long_gaps_stay_open() {
    const PAUSED_AFTER: u32 = 8;
    const MISSING: u32 = 15;
    type Change = fn(u32, &mut Details);
    let as_taken: Change = |_, _| {};
    let without_exposure_times: Change = |_, details| details.exposure_seconds = None;
    // The clock doesn't show the pause then, but the stars do.
    let with_a_new_time: Change = |frame, details| {
        details.shutter_count = Some(5000 + frame);
        if frame > PAUSED_AFTER {
            *details.clock.as_mut().unwrap() -= 3600.0;
        }
    };
    for (what, pause, change, least) in [
        ("a long pause", 400.0, as_taken, 0.9),
        // The gaps in this night are longer than most, and nobody can know that then. So they stay open a little.
        ("no exposure times", 400.0, without_exposure_times, 0.87),
        (
            "a pause that is shorter than the exposures",
            100.0,
            as_taken,
            0.9,
        ),
        (
            "the clock was set back in the pause",
            100.0,
            with_a_new_time,
            0.9,
        ),
    ] {
        println!("{what}");
        let night = MadeUpSequence {
            pauses: vec![(PAUSED_AFTER + 1, pause)],
            ..wide_angle()
        };
        let photos = tempfile::tempdir().unwrap();
        let files = (night.write_with(photos.path(), FileType::Tiff16, change)).unwrap();
        fs::remove_file(&files[MISSING as usize]).unwrap();

        let (picture, _) = stack_folder(&[], photos.path());

        let truth = without_any_gap(&night);
        for before in [PAUSED_AFTER, MISSING - 1] {
            let after = if before == PAUSED_AFTER {
                before + 1
            } else {
                MISSING + 1
            };
            let end = night.capture_time(before) + night.exposure(before);
            let inside = end + 45.0..night.capture_time(after) - 45.0;
            let is_inside = |seconds: f64| inside.contains(&seconds);
            let in_gap = compare(&night, &picture, &truth, is_inside);
            assert_open(&night, &in_gap);
        }
        // The gaps around them are closed all the same.
        let is_far = |seconds: f64| {
            let around = [(PAUSED_AFTER, PAUSED_AFTER + 1), (MISSING - 1, MISSING + 1)];
            around.into_iter().all(|(before, after)| {
                seconds < night.middle(before) || night.middle(after) < seconds
            })
        };
        assert_as_bright(&night, &compare(&night, &picture, &truth, is_far), least);
    }
}

/// The camera paused for moments only, but for longer than it ever needs between two photos.
#[test]
fn short_pauses_stay_open() {
    const PAUSED_AFTER: [u32; 3] = [2, 5, 8];
    let night = MadeUpSequence {
        pauses: PAUSED_AFTER.map(|frame| (frame + 1, 10.0)).to_vec(),
        ..long_lens()
    };

    let (picture, _) = stack(&[], &night, FileType::Tiff16);

    let is_inside = |seconds: f64| {
        PAUSED_AFTER.into_iter().any(|frame| {
            let end = night.capture_time(frame) + night.exposure(frame);
            let middle = (end + night.capture_time(frame + 1)) / 2.0;
            (seconds - middle).abs() < 3.0
        })
    };
    let truth = without_any_gap(&night);
    let shares = |picture| {
        let places = compare(&night, picture, &truth, is_inside);
        places.into_iter().map(|one| one.shares)
    };
    // Where another star came by at another time, a plain stack has light too.
    let (plain, _) = stack(&["--plain"], &night, FileType::Tiff16);
    let dark = shares(&picture).zip(shares(&plain));
    let dark: Vec<_> = dark.filter(|(_, plain)| plain[1] < 0.3).collect();
    assert!(dark.len() >= 20, "only {} places", dark.len());
    for (light, _) in dark {
        assert!(
            light.iter().all(|light| *light < 0.5),
            "{light:.2?} of a trail's light is in a pause"
        );
    }
}

/// Every place is so dark that the gap there is open.
#[track_caller]
fn assert_open(night: &MadeUpSequence, compared: &[Compared]) {
    let moving = |one: &&Compared| piece_of_trail(night, one) > 5.0;
    let compared: Vec<_> = compared.iter().filter(moving).collect();
    assert!(compared.len() > 20, "only {} places", compared.len());
    for Compared {
        star,
        seconds,
        shares,
        ..
    } in compared
    {
        assert!(
            shares.iter().all(|share| *share < 0.5),
            "after {seconds} s, {star:?} is {shares:.2?} times as bright as without the gap"
        );
    }
}

/// If the camera records less than it leaves out, most of each gap would be guessed.
#[test]
fn gaps_that_are_longer_than_the_exposures_stay_open() {
    let night = MadeUpSequence {
        exposure_seconds: 20.0,
        dead_seconds: 30.0,
        ..long_lens()
    };

    let (picture, _) = stack(&[], &night, FileType::Tiff16);

    let mut joins = compare(&night, &picture, &without_any_gap(&night), |_| true);
    joins.retain(|one| one.away_from_join(&night) < 0.05);
    assert_open(&night, &joins);
}

/// What two noisy frames share is never brighter than either, and noise differs from colour to colour. The joins of faint
/// trails still keep their brightness and don't turn green.
#[test]
fn noise_neither_darkens_nor_tints_the_gaps() {
    let night = MadeUpSequence {
        camera: noisy_camera(),
        ..wide_angle()
    };
    let (picture, _) = stack(&[], &night, FileType::Raw);

    let compared = compare(&night, &picture, &without_any_gap(&night), |_| true);

    let average = |faintest: f64, brightest: f64, is_join: bool| {
        let chosen = compared.iter().filter(|one| {
            let from_join = one.away_from_join(&night);
            (faintest..brightest).contains(&one.expected[1])
                && piece_of_trail(&night, one) > 5.0
                && if is_join {
                    from_join < 0.05
                } else {
                    from_join > 0.25
                }
        });
        let shares: Vec<_> = chosen.map(|one| one.shares).collect();
        assert!(shares.len() > 30, "only {} places", shares.len());
        [0, 1, 2].map(|colour| {
            shares.iter().map(|shares| shares[colour]).sum::<f64>() / shares.len() as f64
        })
    };
    for (faintest, brightest) in [(0.05, 0.1), (0.1, 1.0)] {
        let [frames, joins] = [false, true].map(|is_join| average(faintest, brightest, is_join));
        let kept: [f64; 3] = std::array::from_fn(|colour| joins[colour] / frames[colour]);
        let trails = format!("trails with a light of {faintest} to {brightest}: {kept:.3?}");
        assert!(kept.iter().all(|kept| *kept > 0.9), "{trails}");
        let against_green = (kept[0] + kept[2]) / 2.0 / kept[1];
        assert!(against_green > 0.97, "{trails}, which is greener");
        assert!(
            [0, 2]
                .into_iter()
                .all(|colour| (kept[colour] / kept[1] - 1.0).abs() < 0.05),
            "{trails}"
        );
    }
}

/// The light that is everywhere is taken away as noise. Where many faint trails run side by side, closed gaps are nearly
/// everywhere too, but they are no noise.
#[test]
fn faint_trails_stay_as_bright_where_there_are_many() {
    const BETWEEN: f64 = 4.0;
    /// So many stars at the same distance from the pole draw a whole circle.
    const AROUND: u32 = 24;
    let stars = (0..60 * AROUND).map(|star| {
        let distance = 40.0 + BETWEEN * f64::from(star / AROUND);
        Star {
            distance,
            angle: 360.0 / f64::from(AROUND) * f64::from(star % AROUND) + 137.5 * distance,
            colour: [0.04, 0.05, 0.06],
        }
    });
    let night = MadeUpSequence {
        width: 480,
        height: 480,
        pole: (240.0, 240.0),
        stars: stars.collect(),
        exposure_seconds: 150.0,
        dead_seconds: 75.0,
        ..MadeUpSequence::default()
    };

    let (picture, _) = stack(&[], &night, FileType::Tiff16);

    let truth = without_any_gap(&night);
    let mut shares = Vec::new();
    for star in &night.stars {
        for seconds in (2..night.frames - 2).map(|frame| night.middle(frame)) {
            let [light, expected] = [&picture, &truth]
                .map(|picture| light_of_trail(&night, picture, star, seconds, 0.0));
            if let Some((light, expected)) = light.zip(expected) {
                shares.push([0, 1, 2].map(|colour| light[colour] / expected[colour]));
            }
        }
    }
    let usual = [0, 1, 2].map(|colour| {
        let mut shares: Vec<_> = shares.iter().map(|shares| shares[colour]).collect();
        shares.sort_by(f64::total_cmp);
        shares[shares.len() / 2]
    });
    assert!(shares.len() > 1000, "only {} places", shares.len());
    assert!(
        usual.iter().all(|share| *share > 0.9),
        "in the middle of the frames, faint trails usually have {usual:.2?} of their light"
    );
}

/// Turning a frame spreads its light over the points around it, and two frames never fit exactly.
#[test]
fn trails_are_hardly_wider_in_the_gaps() {
    let night = wide_angle();
    let truth = without_any_gap(&night);
    let bright = compare(&night, &truth, &truth, |_| true);
    let widths = |options: &[&str], is_chosen: &dyn Fn(f64) -> bool| {
        let (picture, _) = stack(options, &night, FileType::Tiff16);
        let chosen = bright.iter().filter(|one| {
            piece_of_trail(&night, one) > 5.0 && is_chosen(one.away_from_join(&night))
        });
        let mut widths: Vec<_> = chosen.map(|one| width(&night, &picture, one)).collect();
        widths.sort_by(f64::total_cmp);
        assert!(widths.len() > 200, "only {} places", widths.len());
        [widths[widths.len() / 2], widths[widths.len() * 95 / 100]]
    };

    let joins = widths(&[], &|from_join| from_join < 0.05);

    let plain = widths(&["--plain"], &|from_join| from_join > 0.25);
    assert!(
        joins
            .iter()
            .zip(plain)
            .all(|(join, plain)| join - plain < 0.3),
        "usually and at most, trails are {joins:.2?} pixels wide in the gaps, and {plain:.2?} in the frames of a plain stack"
    );
}

/// How wide a trail is where it is half as bright as in its middle, in pixels.
fn width(
    night: &MadeUpSequence,
    picture: &Light,
    Compared { star, seconds, .. }: &Compared,
) -> f64 {
    const STEP: f64 = 0.02;
    let green = |away: f64| light_of_trail(night, picture, star, *seconds, away).unwrap()[1];
    let middle = green(0.0);
    let side = |to: f64| {
        let mut steps = (0..200).map(|step| STEP * f64::from(step));
        steps.find(|away| green(to * away) < middle / 2.0).unwrap()
    };
    side(-1.0) + side(1.0)
}

/// A night that is stacked twice, the second time with one of its frames from another night.
struct WithOneOtherFrame {
    photos: TempDir,
    without: Light,
    with: Light,
}

impl WithOneOtherFrame {
    const FRAME: u32 = 5;

    fn stack(night: &MadeUpSequence, other: &MadeUpSequence, file_type: FileType) -> Self {
        let (folder, other_folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let photos = night.write(folder.path(), file_type).unwrap();
        let other_photos = other.write(other_folder.path(), file_type).unwrap();
        let (without, _) = stack_folder(&[], folder.path());
        let frame = Self::FRAME as usize;
        fs::copy(&other_photos[frame], &photos[frame]).unwrap();
        let (with, _) = stack_folder(&[], folder.path());
        Self {
            photos: folder,
            without,
            with,
        }
    }
}

/// Where the stars of a night are at some moments, as far as that is in the picture.
fn places_of_stars(night: &MadeUpSequence, moments: &[f64]) -> Vec<(f64, f64)> {
    let places = night.stars.iter().flat_map(|star| {
        let moments = moments.iter();
        moments.map(|moment| night.star_position(star, *moment))
    });
    let is_inside = |&(x, y): &(f64, f64)| {
        (0.0..f64::from(night.width)).contains(&x) && (0.0..f64::from(night.height)).contains(&y)
    };
    places.filter(is_inside).collect()
}

/// Satellites, the lights of an aeroplane and what hot pixels do in a single frame: many lights, most of them on trails.
struct LightsInOneFrame {
    lamps: Vec<Lamp>,
    picture: Light,
    /// The same without them.
    expected: Light,
}

impl LightsInOneFrame {
    /// `stars` says how bright the stars are in that frame, and `sky` how bright its sky is, next to those of the others.
    fn stack(stars: f64, sky: f64) -> Self {
        let clear = long_lens();
        let middle = clear.middle(WithOneOtherFrame::FRAME);
        let moments =
            [-0.4, -0.2, 0.0, 0.2, 0.4].map(|part| middle + part * clear.exposure_seconds);
        let colours = [[0.1, 0.0, 0.0], [0.0, 0.05, 0.0], [0.0, 0.0, 0.2], [0.6; 3]];
        let on_trails = places_of_stars(&clear, &moments).into_iter().step_by(7);
        let on_trails = on_trails.zip(colours.into_iter().cycle());
        let satellite = (0..600).map(|step| {
            let way = f64::from(step);
            ((100.0 + 1.5 * way, 60.0 + way), [0.3; 3])
        });
        let lamps: Vec<_> = (on_trails.chain(satellite))
            .map(|(place, light)| Lamp { place, light })
            .collect();
        let dimmed = |star: &Star| Star {
            colour: star.colour.map(|light| stars * light),
            ..star.clone()
        };
        let lit = MadeUpSequence {
            stars: clear.stars.iter().map(dimmed).collect(),
            sky: clear.sky.map(|light| sky * light),
            lamps: lamps.clone(),
            ..clear.clone()
        };
        let stacked = WithOneOtherFrame::stack(&clear, &lit, FileType::Tiff16);
        Self {
            lamps,
            picture: stacked.with,
            expected: stacked.without,
        }
    }

    /// Each point that is too far from all these lights to show them, with its light and what is expected.
    fn elsewhere(&self) -> impl Iterator<Item = ([f64; 2], [f64; 3], [f64; 3])> {
        const REACH: f64 = 6.0;
        let points = self
            .picture
            .points
            .iter()
            .zip(&self.expected.points)
            .enumerate();
        let points = points.map(|(number, (light, expected))| {
            let place = [number % self.picture.width, number / self.picture.width];
            (place.map(|at| at as f64), *light, *expected)
        });
        points.filter(|([x, y], ..)| {
            let away = |lamp: &Lamp| (lamp.place.0 - x).hypot(lamp.place.1 - y);
            self.lamps.iter().all(|lamp| away(lamp) > REACH)
        })
    }
}

/// Nobody can see so little light.
const UNSEEN: f64 = 0.01;

#[test]
fn a_light_in_one_frame_leaves_no_trace_in_the_gaps() {
    let stacked = LightsInOneFrame::stack(1.0, 1.0);

    let mut checked = 0;
    for (place, light, expected) in stacked.elsewhere() {
        assert!(
            (0..3).all(|colour| light[colour] < expected[colour] + UNSEEN),
            "{place:?} is {light:.3?}, and without the lights in one frame it is {expected:.3?}"
        );
        checked += 1;
    }
    assert!(checked > 100_000, "only {checked} points to check");
}

/// Noise makes room for a little light of one frame, but not for any that would be seen beside the noise. The lights are
/// right beside the gap, at the end of each star's piece of trail.
#[test]
fn a_light_in_one_noisy_frame_hardly_shows_in_the_gaps() {
    let clear = MadeUpSequence {
        camera: noisy_camera(),
        ..long_lens()
    };
    let end = clear.middle(WithOneOtherFrame::FRAME) + 0.43 * clear.exposure_seconds;
    let lamp = |place| Lamp {
        place,
        light: [0.0, 0.0, 0.8],
    };
    let lit = MadeUpSequence {
        lamps: (places_of_stars(&clear, &[end]).into_iter().map(lamp)).collect(),
        ..clear.clone()
    };

    let stacked = WithOneOtherFrame::stack(&clear, &lit, FileType::Raw);

    // The frame itself shows the lights, and so does a plain stack.
    let (plain, _) = stack_folder(&["--plain"], stacked.photos.path());
    let shown = stacked.without.points.iter().zip(&plain.points);
    let spoilt = stacked.with.points.iter().zip(shown);
    let spoilt = spoilt.filter(|(light, (without, plain))| {
        (0..3).any(|colour| light[colour] > without[colour].max(plain[colour]) + 0.05)
    });
    // With other noise in that frame, a few points of the gaps are closed in one of the two stacks only.
    let spoilt = spoilt.count();
    assert!(spoilt <= 5, "{spoilt} points have light of the one frame");
}

/// Behind thin cloud, a trail can be darker than in the next frame even with such a light on it.
#[test]
fn a_light_in_a_frame_with_thin_cloud_does_not_colour_the_gaps() {
    let stacked = LightsInOneFrame::stack(0.8, 2.5);

    let mut wrong = Vec::new();
    let mut checked = 0;
    for (place, light, expected) in stacked.elsewhere() {
        // The cloud can take a part of the light, but the same one of every colour.
        // one colour: this only finds out how thick the cloud was. All three are compared below.
        let part = (light[1] / expected[1]).min(1.0);
        if (0..3).any(|colour| (light[colour] - part * expected[colour]).abs() > UNSEEN) {
            wrong.push(format!("{place:?} is {light:.3?} and not {expected:.3?}"));
        }
        checked += 1;
    }
    assert!(checked > 100_000, "only {checked} points to check");
    // Where the night sky takes away just as much as a frame shows, a point can stay dark in either stack.
    assert!(
        wrong.len() * 100_000 <= checked,
        "{} points, such as {:?}",
        wrong.len(),
        wrong.first()
    );
}
