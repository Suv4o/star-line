//! Which photos of a night are used. Made-up nights are written with test shots, stray frames and choices of the
//! photographer, and the report has to say which photos were left out, and why.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use made_up_sequences::{Details, FileType, ListedNight, MadeUpSequence, Random};
use serde_json::{Value, json};

mod command;

/// Some photos in a row that were taken alike, 2.2 seconds apart.
#[derive(Clone, Copy)]
struct Taken {
    count: u32,
    /// How much longer than usual the camera waited before the first of them.
    pause: f64,
    seconds: f64,
    aperture: f64,
    iso: u32,
}

/// Photos with the settings of the whole night.
fn taken(count: u32, pause: f64) -> Taken {
    Taken {
        count,
        pause,
        seconds: 30.0,
        aperture: 2.8,
        iso: 1600,
    }
}

/// Photos that a timer sets off, however long each is exposed.
fn on_a_timer(interval: f64, exposures: &[f64]) -> Vec<Taken> {
    let before = [&[interval - 2.2], exposures].concat();
    (exposures.iter().zip(before))
        .map(|(&seconds, before)| Taken {
            seconds,
            ..taken(1, interval - before - 2.2)
        })
        .collect()
}

/// Draws a small night with these photos and writes it to a folder. Returns the files in the order they were taken.
fn write(folder: &Path, night: &[Taken]) -> Vec<PathBuf> {
    write_with(folder, night, FileType::Jpeg, |_, _| {})
}

fn write_with(
    folder: &Path,
    night: &[Taken],
    file_type: FileType,
    change: impl Fn(u32, &mut Details),
) -> Vec<PathBuf> {
    let each: Vec<_> = (night.iter())
        .flat_map(|shots| (0..shots.count).map(move |number| (number == 0, shots)))
        .collect();
    let mut clocks = Vec::new();
    let mut clock = 0.0;
    for (is_first, shots) in &each {
        clock += if *is_first { shots.pause } else { 0.0 };
        clocks.push(clock);
        clock += shots.seconds + 2.2;
    }
    let drawn = MadeUpSequence {
        frames: each.len() as u32,
        exposure_seconds: 30.0,
        dead_seconds: 2.2,
        ..MadeUpSequence::of_one_star()
    };
    let described = |frame: u32, details: &mut Details| {
        let (_, shots) = each[frame as usize];
        details.clock = Some(clocks[frame as usize]);
        details.exposure_seconds = Some(shots.seconds);
        details.aperture = Some(shots.aperture);
        details.iso = Some(shots.iso);
        change(frame, details);
    };
    drawn.write_with(folder, file_type, described).unwrap()
}

fn run(input: &Path, out: &Path) -> Output {
    Command::new(command::path())
        .args(["stack", "--on", "processor"])
        .args([input, "--out".as_ref(), out])
        .output()
        .unwrap()
}

/// Stacks a folder or a project and returns the report and what the command said.
#[track_caller]
fn stack(input: &Path) -> (Value, String) {
    let out = tempfile::tempdir().unwrap();
    let output = run(input, out.path());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {error}");
    let report = fs::read(out.path().join("report.json")).unwrap();
    (
        serde_json::from_slice(&report).unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

/// The names of files, as the report gives them.
fn names(files: &[PathBuf]) -> Value {
    let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
    files.iter().map(name).collect()
}

/// Files that were left out for the same reason, as the report lists them.
fn left_out(files: &[PathBuf], reason: &str) -> Vec<Value> {
    let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
    let left_out = |file| json!({ "file": name(file), "reason": reason });
    files.iter().map(left_out).collect()
}

#[test]
fn test_shots_are_left_out() {
    let short = |seconds, pause| Taken {
        seconds,
        ..taken(1, pause)
    };
    let brighter = |pause| Taken {
        seconds: 10.0,
        iso: 6400,
        ..taken(1, pause)
    };
    let nights: [(&str, Vec<Taken>, usize); 17] = [
        (
            "with other settings, now and then",
            vec![
                brighter(0.0),
                brighter(52.0),
                brighter(13.0),
                taken(30, 207.0),
            ],
            3,
        ),
        (
            "shorter and shorter",
            vec![
                short(7.0, 0.0),
                short(4.0, 34.0),
                short(2.0, 0.0),
                short(1.0, 0.0),
                taken(30, 39.0),
            ],
            4,
        ),
        (
            "with the settings of the sequence, but long before it",
            vec![taken(1, 0.0), taken(1, 60.0), taken(30, 45.0)],
            2,
        ),
        (
            "two in a row before the settings were found",
            vec![
                Taken {
                    aperture: 7.1,
                    ..taken(2, 0.0)
                },
                taken(30, 20.0),
            ],
            2,
        ),
        (
            "a long exposure of the land",
            vec![
                Taken {
                    seconds: 240.0,
                    iso: 100,
                    ..taken(1, 0.0)
                },
                taken(30, 500.0),
            ],
            1,
        ),
        (
            "one with the settings of the sequence among others",
            vec![
                short(5.0, 0.0),
                taken(1, 9.0),
                short(1.0, 38.0),
                taken(30, 4.0),
            ],
            3,
        ),
        (
            "with the settings of the sequence, each looked at",
            vec![
                taken(1, 0.0),
                taken(1, 17.0),
                taken(1, 19.0),
                taken(1, 18.0),
                taken(30, 60.0),
            ],
            4,
        ),
        (
            "each looked at for about as long",
            [800, 3200, 400, 1600]
                .into_iter()
                .zip([0.0, 23.0, 25.0, 22.0])
                .map(|(iso, pause)| Taken {
                    iso,
                    ..taken(1, pause)
                })
                .chain([taken(30, 60.0)])
                .collect(),
            4,
        ),
        (
            "short ones, each looked at for a few seconds",
            vec![
                short(2.0, 0.0),
                short(2.0, 6.0),
                short(2.0, 5.5),
                taken(30, 40.0),
            ],
            3,
        ),
        (
            "a short one that was looked at for about as long as a frame takes",
            vec![short(4.0, 0.0), taken(30, 23.0)],
            1,
        ),
        (
            "long ones, each a little different and looked at",
            [
                (60.0, 0.0),
                (80.0, 25.0),
                (100.0, 20.0),
                (75.0, 5.0),
                (95.0, 12.0),
                (70.0, 8.0),
            ]
            .map(|(seconds, pause)| Taken {
                seconds,
                ..taken(1, pause)
            })
            .into_iter()
            .chain([taken(40, 60.0)])
            .collect(),
            6,
        ),
        (
            "a little shorter",
            vec![short(25.0, 0.0), taken(30, 20.0)],
            1,
        ),
        (
            "a shorter one right before the sequence",
            vec![short(10.0, 0.0), taken(30, 3.0)],
            1,
        ),
        (
            "two shorter ones, the second right before the sequence",
            vec![short(10.0, 0.0), short(10.0, 50.0), taken(30, 3.0)],
            2,
        ),
        (
            "daylight, a few in a row",
            vec![
                short(0.01, 0.0),
                short(0.005, 60.0),
                short(0.005, 0.0),
                short(0.005, 0.0),
                taken(40, 900.0),
            ],
            4,
        ),
        (
            "daylight, one after the other",
            (0..20)
                .map(|shot| short(0.01, [1.0, 5.0, 3.0, 7.0][shot % 4]))
                .chain([taken(80, 900.0)])
                .collect(),
            20,
        ),
        (
            "a whole evening of trying",
            (0..15)
                .map(|shot| Taken {
                    iso: [3200, 1600, 800, 1250][shot % 4],
                    ..taken(1, 25.0 + 20.0 * shot as f64)
                })
                .chain([taken(60, 600.0)])
                .collect(),
            15,
        ),
    ];
    for (what, night, tests) in nights {
        let photos = tempfile::tempdir().unwrap();
        let files = write(photos.path(), &night);

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_used"], names(&files[tests..]), "{what}");
        assert_eq!(
            report["frames_left_out"],
            json!(left_out(&files[..tests], "test_shot")),
            "{what}"
        );
        // What happened between the test shots doesn't show in the picture.
        assert!(!said.contains("Breaks in the sequence"), "{what}: {said}");
        assert_eq!(report["settings_changes"], json!([]), "{what}");
        assert!(
            said.contains(&format!("test shots: {tests} photo")),
            "{what}: {said}"
        );
    }
}

/// The time line shows why these photos were left out, and what happened around them.
#[test]
fn the_report_lists_what_happened_around_left_out_frames() {
    let photos = tempfile::tempdir().unwrap();
    let night = [
        taken(1, 0.0),
        taken(1, 60.0),
        taken(1, 64.4 + 70.0),
        taken(12, 45.0),
        taken(12, 100.0),
        Taken {
            seconds: 0.5,
            ..taken(1, 30_000.0)
        },
    ];
    let files = write_with(photos.path(), &night, FileType::Raw, |frame, details| {
        // Two of the test shots aren't there, and the clock was wrong when the first one was taken.
        details.shutter_count = Some(5000 + frame + if frame < 2 { 0 } else { 2 });
        if frame == 0 {
            details.clock = Some(50_000.0);
        }
    });

    let (report, said) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&files[3..27]));
    let breaks = report["breaks"].as_array().unwrap();
    let found: Vec<_> = (breaks.iter())
        .map(|one| {
            let pause = one["pause_seconds"].as_f64().map(f64::round);
            (one["between"].clone(), one["missing_frames"].clone(), pause)
        })
        .collect();
    let between = |frame: usize| names(&files[frame - 1..=frame]);
    assert_eq!(
        found,
        [
            (between(2), json!(2), Some(70.0)),
            (between(3), json!(0), Some(45.0)),
            (between(15), json!(0), Some(100.0)),
            (between(27), json!(0), Some(30_000.0)),
        ]
    );
    assert_eq!(report["clock_changes"][0]["between"], between(1));
    // Only one of them shows in the picture.
    assert!(
        said.contains("Breaks in the sequence: 1 pause. The report"),
        "{said}"
    );
    assert!(!said.contains("clock was changed"), "{said}");
}

/// The night for photos of the window. Its list says what happened, and the report has to say the same.
#[test]
fn the_eventful_night_has_everything_that_the_time_line_marks() {
    let list = include_str!("../../made-up-sequences/nights/eventful.csv");
    let photos = tempfile::tempdir().unwrap();
    let look = MadeUpSequence::of_few_stars();
    let night = ListedNight::read(list).unwrap();
    night.write(photos.path(), look, FileType::Jpeg).unwrap();

    let (report, _) = stack(photos.path());

    let left_out = |number: &str, reason: &str| json!({ "file": format!("DSC_{number}.jpg"), "reason": reason });
    let mut copy = left_out("0020-1", "same_frame");
    copy["as"] = json!("DSC_0020.jpg");
    assert_eq!(
        report["frames_left_out"],
        json!([
            left_out("0001", "test_shot"),
            left_out("0002", "test_shot"),
            left_out("0003", "test_shot"),
            copy,
            left_out("0075", "stray_frame"),
        ])
    );
    // What was said about each step, with the number of the photo after it.
    let steps = |list: &str, what: &str| -> Vec<(String, Value)> {
        let steps = report[list].as_array().unwrap().iter();
        let after = |step: &Value| step["between"][1].as_str().unwrap()[4..8].to_owned();
        steps
            .map(|step| (after(step), step[what].clone()))
            .collect()
    };
    let expected = |steps: &[(&str, Value)]| -> Vec<(String, Value)> {
        let step = |(photo, what): &(&str, Value)| (photo.to_string(), what.clone());
        steps.iter().map(step).collect()
    };
    let pauses = [
        ("0002", json!(170.0)),
        ("0003", json!(200.0)),
        ("0004", json!(260.0)),
        ("0021", json!(610.0)),
        ("0033", json!(0.0)),
        ("0075", json!(30_000.0)),
    ];
    assert_eq!(steps("breaks", "pause_seconds"), expected(&pauses));
    let missing = steps("breaks", "missing_frames");
    assert_eq!(missing[4], ("0033".to_owned(), json!(2)));
    let cut_short = json!("DSC_0042.jpg");
    let settings = [
        ("0042", cut_short.clone()),
        ("0043", cut_short),
        ("0060", json!(null)),
    ];
    assert_eq!(steps("settings_changes", "cut_short"), expected(&settings));
    let clock = [("0051", json!(-3600.0))];
    assert_eq!(steps("clock_changes", "seconds"), expected(&clock));
}

/// A frame that somebody stopped, or started by hand, collected less light than those around it. The report lists it
/// with the settings changes, because its light is evened out too, but says that it isn't one.
#[test]
fn a_frame_that_was_cut_short_is_told_from_new_settings() {
    let lasting = |seconds, count, pause| Taken {
        seconds,
        ..taken(count, pause)
    };
    let at_iso = |iso, count| Taken {
        iso,
        ..taken(count, 0.0)
    };
    let ramp = |frame: u32| lasting(10.0 + 0.5 * f64::from(frame), 1, 0.0);
    // The number of the frame that was cut short, for each settings change, and what the command says.
    let nights = [
        (
            "the last",
            vec![taken(12, 0.0), lasting(11.0, 1, 0.0)],
            vec![Some(13)],
            "1 frame was cut short. ",
        ),
        (
            "the first",
            vec![lasting(2.0, 1, 0.0), taken(12, 0.0)],
            vec![Some(1)],
            "1 frame was cut short. ",
        ),
        (
            "before a pause",
            vec![taken(12, 0.0), lasting(11.0, 1, 0.0), taken(12, 200.0)],
            vec![Some(13), Some(13)],
            "1 frame was cut short. ",
        ),
        (
            "the second to last",
            vec![taken(12, 0.0), lasting(11.0, 1, 0.0), taken(1, 0.0)],
            vec![Some(13), Some(13)],
            "1 frame was cut short. ",
        ),
        (
            "stopped to change the ISO",
            vec![
                at_iso(800, 12),
                Taken {
                    iso: 800,
                    ..lasting(11.0, 1, 0.0)
                },
                at_iso(1600, 12),
            ],
            vec![Some(13), None],
            "The settings were changed once, and 1 frame was cut short. ",
        ),
        (
            "started by hand after the ISO was changed",
            vec![at_iso(800, 12), lasting(11.0, 1, 0.0), at_iso(1600, 12)],
            vec![None, Some(13)],
            "The settings were changed once, and 1 frame was cut short. ",
        ),
        (
            "two in a row",
            vec![
                taken(12, 0.0),
                lasting(11.0, 1, 0.0),
                lasting(14.0, 1, 0.0),
                taken(12, 0.0),
            ],
            vec![Some(13), Some(14), Some(14)],
            "2 frames were cut short. ",
        ),
        (
            "two in a row, and then a new exposure time",
            vec![
                taken(12, 0.0),
                lasting(11.0, 1, 0.0),
                lasting(5.0, 1, 0.0),
                lasting(15.0, 12, 0.0),
            ],
            vec![Some(13), Some(14), None],
            "The settings were changed once, and 2 frames were cut short. ",
        ),
        (
            "a shorter one and a longer one",
            vec![
                taken(12, 0.0),
                lasting(11.0, 1, 0.0),
                lasting(45.0, 1, 0.0),
                taken(12, 0.0),
            ],
            vec![None; 3],
            "The settings were changed 3 times. ",
        ),
        (
            "between frames that are ended by hand",
            vec![
                taken(12, 0.0),
                lasting(11.0, 1, 0.0),
                lasting(31.0, 12, 0.0),
            ],
            vec![Some(13), Some(13)],
            "1 frame was cut short. ",
        ),
        (
            "the last of three",
            vec![taken(2, 0.0), lasting(11.0, 1, 0.0)],
            vec![Some(3)],
            "1 frame was cut short. ",
        ),
        (
            "a few alike between two longer ones",
            vec![
                lasting(20.0, 1, 0.0),
                lasting(11.0, 3, 0.0),
                lasting(17.0, 1, 0.0),
            ],
            vec![None; 2],
            "The settings were changed twice. ",
        ),
        (
            "stopped to change the exposure time",
            vec![
                taken(12, 0.0),
                lasting(11.0, 1, 0.0),
                lasting(15.0, 12, 0.0),
            ],
            vec![Some(13), None],
            "The settings were changed once, and 1 frame was cut short. ",
        ),
        (
            "one frame at each exposure time while it gets dark",
            vec![lasting(15.0, 1, 0.0), lasting(20.0, 1, 0.0), taken(12, 0.0)],
            vec![None; 2],
            "The settings were changed twice. ",
        ),
        (
            "one frame at each exposure time while it gets light",
            vec![taken(12, 0.0), lasting(20.0, 1, 0.0), lasting(15.0, 1, 0.0)],
            vec![None; 2],
            "The settings were changed twice. ",
        ),
        (
            "one frame at each exposure time, shorter and then longer again",
            vec![
                taken(12, 0.0),
                lasting(20.0, 1, 0.0),
                lasting(13.0, 1, 0.0),
                lasting(17.0, 1, 0.0),
                taken(12, 0.0),
            ],
            vec![None; 4],
            "The settings were changed 4 times. ",
        ),
        (
            "two alike",
            vec![taken(12, 0.0), lasting(11.0, 2, 0.0), taken(12, 0.0)],
            vec![None; 2],
            "The settings were changed twice. ",
        ),
        (
            "one frame on the way to a shorter exposure time",
            vec![
                taken(12, 0.0),
                lasting(20.0, 1, 0.0),
                lasting(15.0, 12, 0.0),
            ],
            vec![None; 2],
            "The settings were changed twice. ",
        ),
        (
            "a longer one",
            vec![taken(12, 0.0), lasting(60.0, 1, 0.0)],
            vec![None],
            "The settings were changed once. ",
        ),
        (
            "a last one with another ISO",
            vec![
                taken(12, 0.0),
                Taken {
                    iso: 800,
                    ..lasting(11.0, 1, 0.0)
                },
            ],
            vec![None],
            "The settings were changed once. ",
        ),
        (
            "shorter from then on",
            vec![taken(12, 0.0), lasting(11.0, 12, 0.0)],
            vec![None],
            "The settings were changed once. ",
        ),
        (
            "a new ISO",
            vec![at_iso(400, 12), at_iso(1600, 12)],
            vec![None],
            "The settings were changed once. ",
        ),
        (
            "longer and longer",
            (0..12).map(ramp).collect(),
            vec![None; 11],
            "The settings were changed 11 times. ",
        ),
        (
            "longer and longer up to the longest",
            (0..12).map(ramp).chain([taken(12, 0.0)]).collect(),
            vec![None; 12],
            "The settings were changed 12 times. ",
        ),
    ];
    for (what, night, expected, words) in nights {
        let photos = tempfile::tempdir().unwrap();
        let files = write(photos.path(), &night);

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_left_out"], json!([]), "{what}");
        let changes = report["settings_changes"].as_array().unwrap();
        let found: Vec<_> = changes
            .iter()
            .map(|change| change["cut_short"].clone())
            .collect();
        let name = |frame: usize| names(&files[frame - 1..frame])[0].clone();
        let expected: Vec<_> = (expected.into_iter())
            .map(|frame| frame.map_or(json!(null), name))
            .collect();
        assert_eq!(found, expected, "{what}");
        let words = format!("\n{words}");
        assert!(said.contains(&words), "{what}: {said}");
    }
}

#[test]
fn a_frame_without_an_exposure_time_is_not_called_cut_short() {
    let photos = tempfile::tempdir().unwrap();
    write_with(
        photos.path(),
        &[taken(20, 0.0)],
        FileType::Jpeg,
        |frame, details| {
            details.exposure_seconds = details.exposure_seconds.filter(|_| frame != 9);
        },
    );

    let (report, _) = stack(photos.path());

    for change in report["settings_changes"].as_array().unwrap() {
        assert_eq!(change["cut_short"], json!(null));
    }
}

/// Whoever ends each exposure by hand has about the same time between them, as with a timer. After a longer exposure,
/// that isn't a pause.
#[test]
fn a_longer_exposure_is_no_pause() {
    let photos = tempfile::tempdir().unwrap();
    let by_hand = [
        30.0, 31.2, 28.9, 30.4, 32.3, 29.5, 28.4, 30.2, 33.1, 29.8, 30.6, 28.8, 31.7, 29.4,
    ];
    let lasting = |seconds| Taken {
        seconds,
        ..taken(1, 0.0)
    };
    write(photos.path(), &by_hand.map(lasting));

    let (report, _) = stack(photos.path());

    assert_eq!(report["breaks"], json!([]));
}

/// Each of these looks a little like test shots or stray frames, and isn't.
#[test]
fn frames_of_the_sequence_are_all_used() {
    let at_iso = |iso, count, pause| Taken {
        iso,
        ..taken(count, pause)
    };
    let lasting = |seconds, count, pause| Taken {
        seconds,
        ..taken(count, pause)
    };
    let nights = [
        (
            "a first frame, and a short pause after it",
            vec![taken(1, 0.0), taken(30, 12.0)],
        ),
        (
            "the third frame deleted",
            vec![taken(2, 0.0), taken(57, 32.2)],
        ),
        (
            "the fourth and the fifth frame deleted",
            vec![taken(3, 0.0), taken(55, 64.4)],
        ),
        (
            "a pause after two long exposures",
            vec![lasting(180.0, 2, 0.0), lasting(180.0, 9, 300.0)],
        ),
        (
            "a pause after a very long exposure",
            vec![lasting(600.0, 1, 0.0), lasting(600.0, 9, 700.0)],
        ),
        (
            "shorter exposures first, and a moment to turn the dial",
            vec![lasting(5.0, 10, 0.0), taken(60, 3.0)],
        ),
        (
            "shorter exposures first, and a pause",
            vec![lasting(10.0, 12, 0.0), lasting(240.0, 40, 60.0)],
        ),
        (
            "shorter exposures between two pauses",
            vec![
                lasting(240.0, 30, 0.0),
                lasting(10.0, 8, 60.0),
                lasting(240.0, 12, 60.0),
            ],
        ),
        (
            "three alike before each longer exposure time",
            vec![
                lasting(2.0, 3, 0.0),
                lasting(4.0, 3, 6.0),
                lasting(8.0, 3, 6.0),
                lasting(15.0, 3, 9.0),
                taken(40, 17.0),
            ],
        ),
        (
            "two at each exposure time, and a second to turn the dial",
            vec![
                lasting(2.0, 2, 0.0),
                lasting(4.0, 2, 1.5),
                lasting(8.0, 2, 1.5),
                lasting(15.0, 2, 1.5),
                taken(40, 1.5),
            ],
        ),
        (
            "two with a new ISO at the end, after a short look",
            vec![at_iso(1600, 30, 0.0), at_iso(400, 2, 20.0)],
        ),
        (
            "short ones with a new ISO after the first, and then a pause",
            vec![
                Taken {
                    seconds: 4.0,
                    ..at_iso(400, 1, 0.0)
                },
                Taken {
                    seconds: 4.0,
                    ..at_iso(800, 3, 0.0)
                },
                at_iso(1600, 60, 60.0),
            ],
        ),
        (
            "short exposures, and a moment each time to raise the ISO",
            [400, 800, 1600, 3200]
                .into_iter()
                .zip([2, 2, 2, 60])
                .map(|(iso, count)| Taken {
                    seconds: 2.0,
                    ..at_iso(iso, count, 4.5)
                })
                .collect(),
        ),
        (
            "the ISO raised after every frame, and then a pause",
            vec![
                at_iso(100, 1, 0.0),
                at_iso(200, 1, 7.0),
                at_iso(400, 1, 7.0),
                at_iso(800, 1, 7.0),
                taken(40, 60.0),
            ],
        ),
        (
            "one that was ended by hand between two pauses, and another at the end",
            vec![
                lasting(120.0, 8, 0.0),
                lasting(127.0, 1, 140.0),
                lasting(120.0, 8, 140.0),
                lasting(127.0, 1, 200.0),
            ],
        ),
        (
            "each exposure ended by hand",
            (0..20)
                .map(|frame| lasting(120.0 + f64::from(frame * 7 % 10), 1, 9.0))
                .collect(),
        ),
        (
            "each exposure ended by hand, with a look now and then",
            (0..20)
                .map(|frame| {
                    let look = if frame % 3 == 2 { 80.0 } else { 9.0 };
                    lasting(120.0 + f64::from(frame * 7 % 10), 1, look)
                })
                .collect(),
        ),
        (
            "a pause after the first four frames",
            vec![taken(4, 0.0), taken(40, 40.0)],
        ),
        (
            "a last frame that was cut short",
            vec![taken(30, 0.0), lasting(5.0, 1, 0.0)],
        ),
        (
            "a dusk in which the ISO was raised again and again",
            vec![
                at_iso(100, 6, 0.0),
                at_iso(200, 5, 7.0),
                at_iso(400, 5, 8.0),
                taken(20, 190.0),
            ],
        ),
        (
            "a dusk in which the ISO was raised a little after every second frame",
            [500, 640, 800, 1000, 1250]
                .map(|iso| at_iso(iso, 2, 14.0))
                .into_iter()
                .chain([taken(60, 14.0)])
                .collect(),
        ),
        (
            "a dusk in which the camera itself raised the ISO after every frame",
            (0..20)
                .map(|frame| at_iso(100 + 40 * frame, 1, 0.0))
                .chain([taken(20, 0.0)])
                .collect(),
        ),
        (
            "a few frames before the ISO was raised for the last time",
            vec![at_iso(400, 20, 0.0), at_iso(800, 2, 190.0), taken(20, 14.0)],
        ),
        (
            "the ISO raised for the last few frames",
            vec![taken(30, 0.0), at_iso(3200, 3, 12.0)],
        ),
        (
            "a single frame between two pauses",
            vec![taken(12, 0.0), taken(1, 57.0), taken(12, 40.0)],
        ),
        (
            "two more frames almost an hour later",
            vec![taken(30, 0.0), taken(2, 3000.0)],
        ),
        (
            "the last frames more than an hour later",
            vec![taken(30, 0.0), taken(4, 4200.0)],
        ),
        (
            "two halves with hours in between",
            vec![taken(12, 0.0), taken(12, 9000.0)],
        ),
        (
            "a few frames every few hours",
            vec![taken(6, 0.0), taken(4, 9000.0), taken(4, 9000.0)],
        ),
        (
            "two frames every few hours",
            [taken(6, 0.0)]
                .into_iter()
                .chain([taken(2, 9000.0); 4])
                .collect(),
        ),
        (
            "more than one in four before a pause",
            (0..8)
                .map(|frame| taken(1, 60.0 + 13.0 * f64::from(frame)))
                .chain([taken(20, 300.0)])
                .collect(),
        ),
        (
            "every frame taken by hand",
            (0..24)
                .map(|frame| taken(1, 25.0 + f64::from(frame * 7 % 24) * 6.0))
                .collect(),
        ),
        (
            "taken by hand, and once a few without a rest",
            (0..24)
                .map(|frame| match frame {
                    16 => taken(6, 50.0),
                    _ => taken(1, 25.0 + f64::from(frame * 7 % 24) * 6.0),
                })
                .collect(),
        ),
        (
            "only a few",
            vec![taken(1, 0.0), taken(1, 60.0), taken(2, 200.0)],
        ),
    ];
    for (what, night) in nights {
        let photos = tempfile::tempdir().unwrap();
        let files = write(photos.path(), &night);

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_left_out"], json!([]), "{what}");
        assert_eq!(report["frames_used"], names(&files), "{what}");
        assert!(!said.contains("Not used"), "{what}: {said}");
    }
}

/// A timer goes on while the photographer deletes a photo.
#[test]
fn a_frame_that_was_deleted_from_a_timers_dusk_is_missing_and_no_pause() {
    let photos = tempfile::tempdir().unwrap();
    let dusk: Vec<_> = (0..20).map(|frame| 1.0 + 1.5 * f64::from(frame)).collect();
    let mut night = on_a_timer(35.0, &dusk);
    night[10].pause += 35.0;
    let files = write_with(photos.path(), &night, FileType::Raw, |frame, details| {
        details.shutter_count = Some(5000 + frame + u32::from(frame >= 10));
    });

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_left_out"], json!([]));
    let breaks = report["breaks"].as_array().unwrap();
    assert_eq!(breaks.len(), 1, "{breaks:?}");
    assert_eq!(breaks[0]["between"], names(&files[9..11]));
    assert_eq!(breaks[0]["missing_frames"], 1);
    assert_eq!(breaks[0]["pause_seconds"], 0.0);
}

/// The time between two exposures changes with every other exposure time then, but the camera never pauses.
#[test]
fn a_timer_does_not_pause() {
    let dusk: Vec<_> = (0..45).map(|frame| 1.0 + 0.55 * f64::from(frame)).collect();
    let dawn: Vec<_> = dusk.iter().rev().copied().collect();
    let nights = [
        (
            "a dusk",
            on_a_timer(35.0, &[&dusk[..], &[30.0; 60]].concat()),
        ),
        (
            "a dawn",
            on_a_timer(35.0, &[&[30.0; 60], &dawn[..]].concat()),
        ),
        (
            "two exposure times",
            on_a_timer(35.0, &[[20.0; 30], [30.0; 30]].concat()),
        ),
        (
            "a dusk with a shorter interval",
            [on_a_timer(15.0, &[1.0; 30]), on_a_timer(35.0, &[30.0; 60])].concat(),
        ),
    ];
    for (what, night) in nights {
        let photos = tempfile::tempdir().unwrap();
        let files = write(photos.path(), &night);

        let (report, _) = stack(photos.path());

        assert_eq!(report["frames_left_out"], json!([]), "{what}");
        assert_eq!(report["frames_used"], names(&files), "{what}");
        let pauses = report["breaks"].as_array().unwrap().len();
        // Where the interval changes, one step is like neither.
        assert!(pauses <= 1, "{what}: {pauses}");
    }
}

/// Some timers are off by a second or two, some cameras write no fractions of a second, and some photographers let the
/// interval grow with the exposures.
#[test]
fn a_timer_does_not_have_to_be_exact() {
    let dusk: Vec<_> = (0..30).map(|frame| 1.12_f64.powi(frame)).collect();
    let exposures = [&dusk[..], &[30.0; 60]].concat();
    let off_by = |seconds: f64, mut night: Vec<Taken>| -> Vec<_> {
        let mut random = Random::new(1);
        let mut before = 0.0;
        for taken in &mut night {
            let off = random.between(-seconds, seconds);
            taken.pause += off - before;
            before = off;
        }
        night
    };
    let one_interval = on_a_timer(35.0, &exposures);
    let mut late = off_by(0.7, one_interval.clone());
    late[1].pause += 2.0;
    let mut two_intervals = on_a_timer(
        20.1,
        &[1.0, 2.0, 4.0, 8.0].map(|seconds| [seconds; 8]).concat(),
    );
    two_intervals.extend(on_a_timer(35.0, &[30.0; 60]));
    two_intervals[32].pause = 20.1 - 8.0 - 2.2;
    let growing: Vec<_> = (dusk.iter())
        .map(|&seconds| Taken {
            seconds,
            ..taken(1, 4.0 - 0.1 * seconds)
        })
        .chain([taken(60, 1.0)])
        .collect();
    let mut stopped = Vec::new();
    for (part, seconds) in [2.0, 4.0, 8.0, 15.0, 30.0].into_iter().enumerate() {
        let frames = if part == 4 { 60 } else { 3 + part % 2 };
        let start = stopped.len();
        stopped.extend(on_a_timer(35.0, &vec![seconds; frames]));
        if part > 0 {
            stopped[start].pause = 35.0 - stopped[start - 1].seconds - 2.2 + 12.0;
        }
    }
    // How many steps may look like a pause: those that are off the most, and where the timer was stopped.
    let nights = [
        ("an app that is late after the first frame", late, true, 1),
        (
            "an app in a phone",
            off_by(1.5, one_interval.clone()),
            true,
            4,
        ),
        (
            "a camera that writes whole seconds",
            off_by(0.05, one_interval),
            false,
            0,
        ),
        (
            "whole seconds, and a longer interval at night",
            two_intervals,
            false,
            1,
        ),
        ("an interval that grows", growing, true, 3),
        ("stopped to change the settings", stopped, true, 4),
    ];
    for (what, night, has_fraction, pauses) in nights {
        let photos = tempfile::tempdir().unwrap();
        let files = write_with(photos.path(), &night, FileType::Jpeg, |_, details| {
            // Close to a full second, so that a small difference shows as a whole one.
            details.clock = details.clock.map(|clock| clock + 5.0);
            details.sub_seconds = has_fraction;
        });

        let (report, _) = stack(photos.path());

        assert_eq!(report["frames_left_out"], json!([]), "{what}");
        assert_eq!(report["frames_used"], names(&files), "{what}");
        let breaks = report["breaks"].as_array().unwrap().len();
        assert!(breaks <= pauses, "{what}: {breaks}");
    }
}

#[test]
fn stray_frames_are_left_out() {
    let hours = 3600.0;
    let daylight = |count, pause| Taken {
        seconds: 1.7,
        aperture: 11.0,
        iso: 100,
        ..taken(count, pause)
    };
    let now_and_then = |count: i32, pause: f64| -> Vec<_> {
        (0..count)
            .map(|photo| daylight(1, pause + f64::from(photo * 7 % 8) * 60.0))
            .collect()
    };
    let lit = |pause| Taken {
        seconds: 15.0,
        ..taken(1, pause)
    };
    // The photos before the night, those of the night, and those after it.
    let nights = [
        (
            "daylight on the next morning",
            vec![],
            vec![taken(30, 0.0)],
            vec![daylight(1, 9.8 * hours)],
        ),
        (
            "daylight on the day before",
            vec![daylight(2, 0.0), daylight(1, 400.0)],
            vec![taken(30, 5.0 * hours)],
            vec![],
        ),
        (
            "many photos of the days around it",
            now_and_then(8, 2000.0),
            vec![taken(30, 7.0 * hours)],
            now_and_then(8, 5.0 * hours),
        ),
        (
            "many photos of the sunset, and a short sequence an hour and a half later",
            (0..8)
                .map(|photo| Taken {
                    seconds: 0.01,
                    ..daylight(1, 60.0 + f64::from(photo * 7 % 8) * 20.0)
                })
                .collect(),
            vec![taken(20, 1.5 * hours)],
            vec![],
        ),
        (
            "many photos in a few seconds",
            vec![],
            vec![taken(30, 0.0)],
            vec![Taken {
                seconds: 0.005,
                ..daylight(6, 8.0 * hours)
            }],
        ),
        (
            "many photos in a few seconds, and a night of short exposures",
            vec![],
            vec![Taken {
                seconds: 2.0,
                ..taken(40, 0.0)
            }],
            vec![Taken {
                seconds: 0.005,
                ..daylight(8, 8.0 * hours)
            }],
        ),
        (
            "a long exposure of the land when the night was over",
            vec![],
            vec![taken(30, 0.0)],
            vec![Taken {
                seconds: 240.0,
                iso: 100,
                ..taken(1, 100.0)
            }],
        ),
        (
            "the land lit by a torch when the night was over",
            vec![],
            vec![taken(30, 0.0)],
            vec![lit(130.0), lit(12.0)],
        ),
        (
            "with the settings of the sequence, but on the next night",
            vec![],
            vec![taken(30, 0.0)],
            vec![taken(2, 23.0 * hours)],
        ),
    ];
    for (what, before, night, after) in nights {
        let photos = tempfile::tempdir().unwrap();
        let count = |shots: &[Taken]| {
            shots
                .iter()
                .map(|shots| shots.count as usize)
                .sum::<usize>()
        };
        let start = count(&before);
        let end = start + count(&night);
        let files = write(photos.path(), &[before, night, after].concat());

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_used"], names(&files[start..end]), "{what}");
        let strays = [&files[..start], &files[end..]].concat();
        assert_eq!(
            report["frames_left_out"],
            json!(left_out(&strays, "stray_frame")),
            "{what}"
        );
        assert!(!said.contains("Breaks in the sequence"), "{what}: {said}");
        assert!(
            said.contains("aren't part of the sequence: "),
            "{what}: {said}"
        );
    }
}

/// After a short exposure, a timer waits. If the photographer stops it again and again in the dusk, most steps have such
/// a wait, and still the camera doesn't need it.
#[test]
fn a_pause_shows_also_after_a_dusk_with_a_timer() {
    let photos = tempfile::tempdir().unwrap();
    let mut night = Vec::new();
    for (seconds, frames) in [(10.0, 9), (20.0, 9), (30.0, 3)] {
        let start = night.len();
        night.extend(on_a_timer(245.0, &vec![seconds; frames]));
        night[start].pause += 20.0;
    }
    let start = night.len();
    night.extend(on_a_timer(245.0, &[240.0; 6]));
    night[start].pause = 245.0 - 30.0 - 2.2;
    night[start + 3].pause += 100.0;
    let files = write(photos.path(), &night);

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_left_out"], json!([]));
    let breaks = report["breaks"].as_array().unwrap();
    let last = breaks.last().unwrap();
    assert_eq!(last["between"], names(&files[23..25]), "{breaks:?}");
}

/// Half of the steps are pauses here, and still a pause isn't what is usual.
#[test]
fn a_very_short_sequence_is_told_from_the_photos_around_it() {
    let photos = tempfile::tempdir().unwrap();
    let files = write(
        photos.path(),
        &[taken(1, 0.0), taken(3, 60.0), taken(1, 9000.0)],
    );

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&files[1..4]));
    let reasons = [(&files[..1], "test_shot"), (&files[4..], "stray_frame")];
    let expected: Vec<_> = (reasons.into_iter())
        .flat_map(|(files, reason)| left_out(files, reason))
        .collect();
    assert_eq!(report["frames_left_out"], json!(expected));
}

/// A night with everything that photographers do in the right order, drawn at random.
struct RandomNight {
    tests: Vec<Taken>,
    /// Every part has at least three frames without a pause.
    sequence: Vec<Taken>,
    strays: Vec<Taken>,
    has_whole_seconds: bool,
}

/// The first frames of a sequence before `seconds` each, in ways that photographers have when it gets dark. `interval`
/// is that of their timer, if they use one.
fn dusk(random: &mut Random, seconds: f64, interval: Option<f64>) -> Vec<Taken> {
    let lasting = |seconds, count, pause| Taken {
        seconds,
        ..taken(count, pause)
    };
    let shorter = |random: &mut Random| {
        let mut shorter: Vec<_> = [2.0, 4.0, 5.0, 8.0, 10.0, 15.0, 20.0, 30.0]
            .into_iter()
            .filter(|&shorter| shorter < 0.8 * seconds && random.happens(0.5))
            .collect();
        shorter.truncate(4);
        shorter
    };
    match interval {
        // Longer and longer, with a timer that isn't exact.
        Some(interval) if random.happens(0.5) => {
            let frames = 8 + random.below(40);
            let grows = |frame| 1.0 + f64::from(frame) * (seconds - 1.0) / f64::from(frames);
            let exposures: Vec<_> = (0..frames).map(grows).collect();
            let mut dusk = on_a_timer(interval, &exposures);
            let off = random.one_of(&[0.0, 0.05, (0.08 * interval).min(1.5)]);
            let mut before = 0.0;
            for taken in &mut dusk {
                let now = random.between(-off, off);
                taken.pause += now - before;
                before = now;
            }
            dusk
        }
        // The photographer stops the timer after a few frames to change the settings.
        Some(interval) => {
            let mut dusk = Vec::new();
            let mut rest = 0.0;
            for seconds in shorter(random) {
                let start = dusk.len();
                let frames = 3 + random.below(8) as usize;
                dusk.extend(on_a_timer(interval, &vec![seconds; frames]));
                dusk[start].pause = rest;
                rest = interval - seconds - 2.2 + random.between(0.0, 20.0);
            }
            dusk
        }
        // The same, without a timer.
        None => (shorter(random).into_iter())
            .map(|seconds| lasting(seconds, 3 + random.below(10), random.between(0.0, 10.0)))
            .collect(),
    }
}

impl RandomNight {
    fn new(seed: u32) -> Self {
        let mut random = Random::new(seed);
        let mut one_of = |many: &[f64]| many[(random.uniform() * many.len() as f64) as usize];
        let seconds = one_of(&[8.0, 15.0, 20.0, 30.0, 30.0, 30.0, 60.0, 240.0]);
        let has_dusk = one_of(&[0.0, 1.0]) == 1.0;
        let length = seconds + 2.2;
        let isos = [400.0, 800.0, 1600.0, 3200.0, 6400.0];

        let mut tests = Vec::new();
        let mut rest = 0.0; // after the photo before
        for _ in 0..one_of(&[0.0, 1.0, 1.0, 2.0, 4.0]) as usize {
            let exposed = one_of(&[seconds, seconds, 1.0, 4.0, 8.0, 200.0]);
            // Two long ones in a row would be a good part of a trail.
            let in_a_row = if exposed < 100.0 { 2.0 } else { 1.0 };
            let test = Taken {
                seconds: exposed,
                iso: one_of(&isos) as u32,
                ..taken(one_of(&[1.0, 1.0, in_a_row]) as u32, rest)
            };
            // Not as long as the interval of a timer, or it would look like a part of the dusk.
            let shortest = if has_dusk { 2.7 } else { 1.1 };
            rest = one_of(&[shortest, 2.7, 6.3, 20.6]) * (test.seconds.max(seconds) + 2.2);
            tests.push(test);
        }

        let mut iso = 1600;
        let mut sequence = Vec::new();
        // The timer goes on through the night. Between two exposures, it may wait longer than the camera needs.
        let waits = one_of(&[0.0, 3.0, 12.0]);
        let is_on_timer = has_dusk && one_of(&[0.0, 1.0, 1.0]) == 1.0;
        let interval = length + if is_on_timer { waits } else { 0.0 };
        if has_dusk {
            let mut random = Random::new(seed);
            sequence = dusk(&mut random, seconds, is_on_timer.then_some(interval));
            if let Some(last) = sequence.last() {
                let last = if is_on_timer {
                    interval - last.seconds - 2.2
                } else {
                    5.0
                };
                sequence[0].pause = rest;
                rest = last;
            }
        }
        for part in 0..one_of(&[1.0, 2.0, 3.0, 5.0]) as u32 {
            // The camera paused, frames were deleted, or somebody raised the ISO, quickly or not.
            let (pause, is_new) = match one_of(&[0.0, 1.0, 2.0, 3.0]) as u32 {
                0 => (one_of(&[4.0, 25.0, 90.0, 700.0, 5000.0]), false),
                1 => (one_of(&[1.0, 2.0, 5.0]) * interval, false),
                2 => (one_of(&[2.0, 5.0, 7.0]), true),
                _ => (one_of(&[20.0, 60.0, 300.0]), true),
            };
            if is_new {
                iso = one_of(&isos) as u32;
            }
            let count = if part == 1 {
                20.0
            } else {
                one_of(&[3.0, 4.0, 9.0, 25.0])
            };
            let start = sequence.len();
            let frames = on_a_timer(interval, &vec![seconds; count as usize]);
            sequence.extend(frames.iter().map(|frame| Taken { iso, ..*frame }));
            sequence[start].pause = if part == 0 {
                rest
            } else {
                pause + interval - length
            };
        }

        let strays = (0..one_of(&[0.0, 0.0, 1.0, 2.0]) as u32).map(|_| {
            let (seconds, count) = [(0.002, 1), (0.002, 6), (0.5, 2), (200.0, 1)]
                [one_of(&[0.0, 1.0, 2.0, 3.0]) as usize];
            Taken {
                seconds,
                aperture: 11.0,
                iso: 100,
                ..taken(count, one_of(&[9000.0, 30_000.0]))
            }
        });
        let strays = strays.collect();
        // Whoever ends each exposure by hand is never exact.
        if !has_dusk && seconds >= 60.0 && one_of(&[0.0, 1.0]) == 1.0 {
            for (frame, taken) in sequence.iter_mut().enumerate() {
                taken.seconds *= one_of(&[0.97, 0.99, 1.0, 1.01, 1.04]);
                taken.pause += if frame > 0 {
                    one_of(&[1.0, 3.0, 8.0])
                } else {
                    0.0
                };
            }
        }
        Self {
            tests,
            sequence,
            strays,
            has_whole_seconds: one_of(&[0.0, 0.0, 1.0]) == 1.0,
        }
    }
}

/// Which nights to draw. `START=5000 NIGHTS=600` tries some that nobody has tried yet.
fn random_nights() -> Range<u32> {
    let number = |name, usual| std::env::var(name).map_or(usual, |number| number.parse().unwrap());
    let first = number("START", 0);
    first..first + number("NIGHTS", 120)
}

/// How the app decides may change, but not this: a sequence loses none of its frames, wherever the camera paused.
/// Without a shutter count, a test shot may stay in, because frames may have been deleted after it.
#[test]
fn random_nights_lose_none_of_their_frames() {
    let count = |some: &[Taken]| some.iter().map(|some| some.count as usize).sum::<usize>();
    let mut wrong = Vec::new();
    let nights = random_nights();
    for seed in nights.clone() {
        let night = RandomNight::new(seed);
        let (tests, sequence) = (count(&night.tests), count(&night.sequence));
        let strays = count(&night.strays);
        let is_later = |part: &Taken| part.pause > 3600.0;
        let parts = night.sequence.iter().skip(1).position(is_later);
        let evening =
            count(&night.sequence[..parts.map_or(night.sequence.len(), |parts| parts + 1)]);
        let photos = tempfile::tempdir().unwrap();
        let is_counted = seed % 2 == 0;
        let file_type = if is_counted {
            FileType::Raw
        } else {
            FileType::Jpeg
        };
        let all = [night.tests, night.sequence, night.strays].concat();
        let files = write_with(photos.path(), &all, file_type, |frame, details| {
            details.shutter_count = is_counted.then_some(5000 + frame);
            details.sub_seconds = !night.has_whole_seconds;
        });

        let (report, _) = stack(photos.path());

        let used = names(&files[tests..tests + sequence]);
        let is_used = |file: &Value| report["frames_used"].as_array().unwrap().contains(file);
        let used = used.as_array().unwrap().iter();
        let kept = used.filter(|file| is_used(file)).count();
        let lost = sequence - kept;
        // If more than one in four of an evening would be left out, all of them stay.
        let is_exact =
            is_counted && tests * 4 <= tests + evening && (tests + strays) * 2 < files.len();
        let others = report["frames_used"].as_array().unwrap().len() - kept;
        if lost > 0 || is_exact && others > 0 {
            wrong.push(format!("night {seed}: {lost} of {sequence} lost, {others} of {tests} and {strays} others used"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        nights.len(),
        wrong.join("\n")
    );
}

/// A night without test shots, drawn at random, and what happened in it.
#[derive(Default)]
struct Eventful {
    night: Vec<Taken>,
    /// `None` if nothing but the end of one exposure starts the next.
    interval: Option<f64>,
    /// Then the settings change a little all the time.
    is_ended_by_hand: bool,
    settings: Option<(f64, u32)>,
    /// The places of the photos after a pause.
    pauses: Vec<usize>,
    /// The places of the first photos with new settings.
    new_settings: Vec<usize>,
    cut_short: Vec<usize>,
}

impl Eventful {
    fn new(seed: u32) -> Self {
        const TIMES: [f64; 8] = [2.0, 4.0, 8.0, 10.0, 15.0, 20.0, 25.0, 30.0];
        let mut random = Random::new(seed);
        let on_timer = [32.3, 35.0, 44.0];
        let mut all = Self::default();
        match random.below(3) {
            0 => all.interval = Some(random.one_of(&on_timer)),
            1 => all.is_ended_by_hand = true,
            _ => {}
        }
        let (mut time, mut iso) = (3 + random.below(5) as usize, 1600);
        // As it gets dark, one frame at each exposure time.
        if random.happens(0.3) {
            for &seconds in &TIMES[time - 2..time] {
                all.take(&mut random, seconds, iso, 0.0);
            }
        }
        let parts = 1 + random.below(4);
        for part in 0..parts {
            let is_paused = part > 0 && random.happens(0.4);
            // A shorter pause after a short exposure can last until just when the next frame would have been due. That is
            // how a timer looks, so the app can't tell.
            let pause = random.one_of(&[33.0, 45.0, 200.0, 1000.0]);
            for frame in 0..3 + random.below(10) {
                let pause = if is_paused && frame == 0 { pause } else { 0.0 };
                all.take(&mut random, TIMES[time], iso, pause);
            }
            let before = time;
            if random.happens(0.5) {
                time = 3 + random.below(5) as usize;
            }
            if random.happens(0.3) {
                // Two at the end would look like the dawn.
                let is_twice = part + 1 < parts && random.happens(0.3);
                for share in [0.17, 0.45, 0.57]
                    .iter()
                    .skip(random.below(2) as usize)
                    .take(1 + usize::from(is_twice))
                {
                    all.cut_short.push(all.night.len());
                    all.add(share * TIMES[before.min(time)], iso, 0.0);
                }
            } else if part + 1 == parts {
                // And as it gets light again.
                for &seconds in TIMES[before - 2..before].iter().rev() {
                    all.take(&mut random, seconds, iso, 0.0);
                }
            } else if random.happens(0.3) {
                let on_the_way = TIMES[before.min(time)..=before.max(time)].iter();
                let on_the_way: Vec<_> = if before < time {
                    on_the_way.copied().collect()
                } else {
                    on_the_way.rev().copied().collect()
                };
                for seconds in on_the_way {
                    all.take(&mut random, seconds, iso, 0.0);
                }
            }
            if random.happens(0.3) {
                iso = random.one_of(&[400, 800, 1600, 3200]);
            }
        }
        all
    }

    /// Takes a photo as the photographer wants it.
    fn take(&mut self, random: &mut Random, seconds: f64, iso: u32, pause: f64) {
        let place = self.night.len();
        let before = self.settings.replace((seconds, iso));
        if before.is_some_and(|before| before != (seconds, iso)) {
            self.new_settings.push(place);
        }
        if pause > 0.0 {
            self.pauses.push(place);
        }
        let off = if self.is_ended_by_hand {
            random.between(0.96, 1.04)
        } else {
            1.0
        };
        self.add(off * seconds, iso, pause);
    }

    fn add(&mut self, seconds: f64, iso: u32, pause: f64) {
        let wait = (self.interval.zip(self.night.last()))
            .map_or(0.0, |(interval, last)| interval - last.seconds - 2.2);
        self.night.push(Taken {
            seconds,
            iso,
            ..taken(1, wait + pause)
        });
    }
}

/// Neither is anything made up, nor is anything missing.
#[test]
fn random_nights_are_reported_as_they_were() {
    let mut wrong = Vec::new();
    let nights = random_nights();
    for seed in nights.clone() {
        let night = Eventful::new(seed);
        let photos = tempfile::tempdir().unwrap();
        let is_counted = seed % 2 == 0;
        let file_type = if is_counted {
            FileType::Raw
        } else {
            FileType::Jpeg
        };
        let files = write_with(photos.path(), &night.night, file_type, |frame, details| {
            details.shutter_count = is_counted.then_some(5000 + frame);
        });

        let (report, _) = stack(photos.path());

        let names = names(&files);
        let place = |file: &Value| {
            let mut names = names.as_array().unwrap().iter();
            names.position(|name| name == file).unwrap()
        };
        let list = |name: &str| report[name].as_array().unwrap().iter();
        let after = |one: &Value| place(&one["between"][1]);
        let changes = || list("settings_changes");
        let pauses: Vec<_> = list("breaks").map(after).collect();
        let new_settings: Vec<_> = (changes().filter(|change| change["cut_short"].is_null()))
            .map(after)
            .collect();
        let mut cut_short: Vec<_> = (changes().map(|change| &change["cut_short"]))
            .filter(|file| !file.is_null())
            .map(place)
            .collect();
        cut_short.dedup();
        let left_out = list("frames_left_out").count();
        let is_right = left_out == 0
            && pauses == night.pauses
            && (night.is_ended_by_hand
                || new_settings == night.new_settings && cut_short == night.cut_short);
        if !is_right {
            wrong.push(format!(
                "night {seed}: {left_out} left out, pauses {pauses:?} and not {:?}, new settings {new_settings:?} and not \
                 {:?}, cut short {cut_short:?} and not {:?}",
                night.pauses, night.new_settings, night.cut_short
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        nights.len(),
        wrong.join("\n")
    );
}

/// The photographer changed the settings in the middle of the night, and tried them out first.
#[test]
fn test_shots_in_the_middle_of_the_night_are_left_out() {
    let photos = tempfile::tempdir().unwrap();
    let night = [
        taken(12, 0.0),
        Taken {
            seconds: 2.2,
            ..taken(1, 189.0)
        },
        Taken {
            iso: 3200,
            ..taken(12, 18.0)
        },
    ];
    let files = write_with(photos.path(), &night, FileType::Raw, |frame, details| {
        details.shutter_count = Some(5000 + frame);
    });

    let (report, _) = stack(photos.path());

    let used = [&files[..12], &files[13..]].concat();
    assert_eq!(report["frames_used"], names(&used));
    assert_eq!(
        report["frames_left_out"],
        json!(left_out(&files[12..13], "test_shot"))
    );
    // It isn't missing: it is there, only not used.
    let breaks = report["breaks"].as_array().unwrap();
    let between: Vec<_> = breaks.iter().map(|one| one["between"].clone()).collect();
    assert_eq!(between, [names(&files[11..13]), names(&files[12..14])]);
    assert!(
        breaks.iter().all(|one| one["missing_frames"] == 0),
        "{breaks:?}"
    );
    let changes = report["settings_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(
        changes[0]["between"],
        names(&[files[11].clone(), files[13].clone()])
    );
}

/// Stacks the photos in a folder as a project with these choices.
#[track_caller]
fn stack_choosing(photos: &Path, leave_out: Value, bring_back: Value) -> (Value, String) {
    let home = tempfile::tempdir().unwrap();
    stack(&project(home.path(), photos, leave_out, bring_back))
}

fn project(home: &Path, photos: &Path, leave_out: Value, bring_back: Value) -> PathBuf {
    let project = json!({
        "version": 1,
        "photos": photos,
        "leave_out": leave_out,
        "bring_back": bring_back,
    });
    let file = home.join("night.json");
    fs::write(&file, project.to_string()).unwrap();
    file
}

#[test]
fn the_photographers_choice_wins() {
    let photos = tempfile::tempdir().unwrap();
    let test_shot = Taken {
        iso: 6400,
        ..taken(1, 0.0)
    };
    let night = [test_shot, taken(1, 70.0), taken(20, 80.0), taken(1, 9000.0)];
    let files = write(photos.path(), &night);
    let name = |place: usize| names(&files)[place].clone();
    let (by_itself, _) = stack(photos.path());
    assert_eq!(by_itself["frames_used"], names(&files[2..22]));
    assert_eq!(by_itself["frames_brought_back"], json!([]));

    let leave_out = json!([name(2), name(9)]);
    let bring_back = json!([name(0), name(22), name(5)]);
    let (report, said) = stack_choosing(photos.path(), leave_out, bring_back);

    let used = [&files[..1], &files[3..9], &files[10..]].concat();
    assert_eq!(report["frames_used"], names(&used));
    let by_choice = |place| json!({ "file": name(place), "reason": "your_choice" });
    let test_shot = |place| json!({ "file": name(place), "reason": "test_shot" });
    assert_eq!(
        report["frames_left_out"],
        json!([test_shot(1), by_choice(2), by_choice(9)])
    );
    // Frame 5 would have been used anyway.
    let stray = json!({ "file": name(22), "reason": "stray_frame" });
    assert_eq!(report["frames_brought_back"], json!([test_shot(0), stray]));
    assert!(
        said.contains("the project leaves them out: 2 photos"),
        "{said}"
    );
    assert!(
        said.contains("the project brings them back: 2 photos"),
        "{said}"
    );
}

/// Of photos that show the same, one is used. The photographer says which.
#[test]
fn a_duplicate_that_is_brought_back_takes_the_place_of_the_other() {
    let photos = tempfile::tempdir().unwrap();
    let files = write(photos.path(), &[taken(12, 0.0)]);
    for name in ["edited.jpg", "edited again.jpg"] {
        fs::copy(&files[4], photos.path().join(name)).unwrap();
    }
    let with = |name: &str| {
        let mut used = names(&files);
        used[4] = json!(name);
        used
    };
    let same = |file: &str, of: &str| json!({ "file": file, "reason": "same_frame", "as": of });

    let (report, _) = stack_choosing(photos.path(), json!([]), json!(["edited.jpg"]));
    assert_eq!(report["frames_used"], with("edited.jpg"));
    let others = ["edited again.jpg", "frame-0005.jpg"].map(|name| same(name, "edited.jpg"));
    assert_eq!(report["frames_left_out"], json!(others));
    assert_eq!(
        report["frames_brought_back"],
        json!([same("edited.jpg", "frame-0005.jpg")])
    );

    // Whoever leaves out a frame doesn't want to see its duplicate instead.
    let (report, _) = stack_choosing(photos.path(), json!(["frame-0005.jpg"]), json!([]));
    let used = [&files[..4], &files[5..]].concat();
    assert_eq!(report["frames_used"], names(&used));

    // Both, if that is what somebody asks for.
    let both = json!(["edited.jpg", "frame-0005.jpg"]);
    let (report, _) = stack_choosing(photos.path(), json!([]), both);
    assert_eq!(report["frames_used"].as_array().unwrap().len(), 13);
}

#[test]
fn a_photo_that_may_be_from_another_camera_can_be_brought_back() {
    let photos = tempfile::tempdir().unwrap();
    // Two cameras, and a photo that lost what it said about its own.
    let night = [taken(14, 0.0)];
    let files = write_with(photos.path(), &night, FileType::Jpeg, |frame, details| {
        details.model = match frame {
            3 => Some("NIKON D7200"),
            7 => None,
            _ => Some("NIKON D800"),
        };
    });
    let one = |place: usize| json!([names(&files)[place]]);
    let (report, _) = stack(photos.path());
    let reasons = |report: &Value| {
        let photos = report["frames_left_out"].as_array().unwrap();
        let reasons = photos.iter().map(|photo| photo["reason"].clone());
        reasons.collect::<Vec<_>>()
    };
    assert_eq!(reasons(&report), ["other_camera", "maybe_other_camera"]);

    let (report, _) = stack_choosing(photos.path(), json!([]), one(7));
    assert_eq!(reasons(&report), ["other_camera"]);
    let used = [&files[..3], &files[4..]].concat();
    assert_eq!(report["frames_used"], names(&used));

    // With a duplicate of it that is brought back too, each is used once.
    let duplicate = photos.path().join("again.jpg");
    fs::copy(&files[7], &duplicate).unwrap();
    let both = json!([names(&files)[7], "again.jpg"]);
    let (report, _) = stack_choosing(photos.path(), json!([]), both);
    assert_eq!(report["frames_used"].as_array().unwrap().len(), 14);
    fs::remove_file(duplicate).unwrap();

    // Two cameras are never mixed.
    let home = tempfile::tempdir().unwrap();
    let project = project(home.path(), photos.path(), json!([]), one(3));
    let output = run(&project, &home.path().join("out"));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    for word in ["frame-0004.jpg", "another camera"] {
        assert!(error.contains(word), "{error}");
    }
}

/// The page shows a choice before the engine has stacked with it, so it follows the same rules. These cases keep the two
/// together: the engine has to give these reports, and `choices.spec.ts` expects the page to say the same.
#[test]
fn the_page_and_the_engine_follow_choices_alike() {
    let photos = tempfile::tempdir().unwrap();
    // Two test shots before the sequence. In it, one photo is from another camera, and one lost what it said about its
    // own. Some are there again.
    let night = [taken(2, 0.0), taken(20, 300.0)];
    let files = write_with(photos.path(), &night, FileType::Jpeg, |frame, details| {
        details.model = match frame {
            14 => Some("NIKON D7200"),
            17 => None,
            _ => Some("NIKON D800"),
        };
    });
    for (frame, name) in [
        (0, "a.jpg"),
        (14, "b.jpg"),
        (17, "c.jpg"),
        (9, "d.jpg"),
        (9, "e.jpg"),
    ] {
        fs::copy(&files[frame], photos.path().join(name)).unwrap();
    }
    let frame = |number: u32| format!("frame-{number:04}.jpg");
    let mut cases = Vec::new();
    for (leave_out, bring_back) in [
        (vec![], vec![]),
        (vec![frame(7)], vec![]),
        (vec![], vec![frame(1)]),
        (vec![], vec!["a.jpg".to_owned()]),
        (vec![], vec!["c.jpg".to_owned()]),
        (vec![], vec![frame(18)]),
        (vec![], vec!["d.jpg".to_owned()]),
        (vec![frame(10)], vec![]),
        (
            vec![frame(3), frame(14)],
            vec![frame(2), "e.jpg".to_owned()],
        ),
    ] {
        let (report, _) = stack_choosing(photos.path(), json!(leave_out), json!(bring_back));
        let what_the_page_reads = [
            "frames_used",
            "order",
            "time_line",
            "photos_are_raw",
            "breaks",
            "settings_changes",
            "clock_changes",
            "frames_left_out",
            "frames_brought_back",
            "files_ignored",
            "cameras",
        ];
        let report: serde_json::Map<_, _> = (what_the_page_reads.into_iter())
            .map(|key| (key.to_owned(), report[key].clone()))
            .collect();
        cases.push(json!({ "leave_out": leave_out, "bring_back": bring_back, "report": report }));
    }

    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/page/tests/choices.json");
    if std::env::var_os("STAR_LINE_RECORD").is_some() {
        // One line for each, so that a change is easy to see.
        let lines: Vec<_> = cases.iter().map(Value::to_string).collect();
        fs::write(&file, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }
    let recorded: Vec<Value> = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(cases.len(), recorded.len(), "record the cases again");
    let test_shots = left_out(&files[..2], "test_shot");
    assert_eq!(
        cases[0]["report"]["frames_left_out"].as_array().unwrap()[5..7],
        test_shots
    );
    for (now, recorded) in cases.iter().zip(&recorded) {
        assert_eq!(
            now, recorded,
            "if this is meant to change, record the cases again with STAR_LINE_RECORD=1"
        );
    }
}

#[test]
fn choices_that_cannot_be_followed_are_explained() {
    let photos = tempfile::tempdir().unwrap();
    let files = write(photos.path(), &[taken(6, 0.0)]);
    let all = names(&files);
    for (leave_out, bring_back, words) in [
        (
            json!(["frame-0007.jpg"]),
            json!([]),
            ["frame-0007.jpg", "isn't among the photos"],
        ),
        (
            json!([]),
            json!(["frame-0007.jpg"]),
            ["frame-0007.jpg", "isn't among the photos"],
        ),
        (
            json!([all[1]]),
            json!([all[1]]),
            ["frame-0002.jpg", "both leaves out and brings back"],
        ),
        (all.clone(), json!([]), ["every photo", "left out"]),
    ] {
        let home = tempfile::tempdir().unwrap();
        let out = home.path().join("out");
        let project = project(home.path(), photos.path(), leave_out, bring_back);
        let output = run(&project, &out);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{words:?}");
        assert!(words.iter().all(|word| error.contains(word)), "{error}");
        assert!(!out.exists(), "{words:?}");
    }
}

/// The window draws its time line from this list.
#[test]
fn the_report_lists_every_photo_in_the_order_it_was_taken() {
    let photos = tempfile::tempdir().unwrap();
    let test_shot = Taken {
        seconds: 8.0,
        aperture: 4.0,
        iso: 6400,
        ..taken(1, 0.0)
    };
    let night = [test_shot, taken(12, 40.0), taken(1, 9000.0)];
    let files = write_with(photos.path(), &night, FileType::Jpeg, |frame, details| {
        if frame == 5 {
            details.model = Some("NIKON D7200");
        }
        if frame == 8 {
            details.aperture = None;
        }
    });
    fs::copy(&files[3], photos.path().join("again.jpg")).unwrap();
    // A picture that lost everything the camera wrote into it.
    image::open(&files[9])
        .unwrap()
        .save(photos.path().join("a sketch.png.jpg"))
        .unwrap();

    let (report, _) = stack(photos.path());

    let line = report["time_line"].as_array().unwrap();
    let listed: Vec<_> = line.iter().map(|one| one["file"].clone()).collect();
    let mut expected = names(&files).as_array().unwrap().clone();
    expected.insert(4, json!("again.jpg"));
    expected.push(json!("a sketch.png.jpg"));
    assert_eq!(listed, expected);
    let entry = |file: Value, taken, seconds, aperture, iso, automatic: Option<&str>| {
        json!({
            "file": file,
            "taken": taken,
            "exposure_seconds": seconds,
            "aperture": aperture,
            "iso": iso,
            "automatic": automatic.map(|reason| json!({ "reason": reason })),
        })
    };
    let name = |place: usize| names(&files)[place].clone();
    assert_eq!(
        line[0],
        entry(
            name(0),
            json!("2024-01-10 20:00:00"),
            json!(8.0),
            json!(4.0),
            json!(6400.0),
            Some("test_shot")
        )
    );
    // 8 s and the dead time, the pause, and seven frames more.
    assert_eq!(
        line[9],
        entry(
            name(8),
            json!("2024-01-10 20:04:35"),
            json!(30.0),
            json!(null),
            json!(1600.0),
            None
        )
    );
    let nothing = json!(null);
    assert_eq!(
        line[15],
        entry(
            json!("a sketch.png.jpg"),
            nothing.clone(),
            nothing.clone(),
            nothing.clone(),
            nothing,
            Some("maybe_other_camera")
        )
    );
}

#[test]
fn the_report_says_whether_the_photos_are_raw_files() {
    for (file_type, is_raw) in [
        (FileType::Raw, true),
        (FileType::Jpeg, false),
        (FileType::Tiff16, false),
    ] {
        let photos = tempfile::tempdir().unwrap();
        write_with(photos.path(), &[taken(3, 0.0)], file_type, |_, _| {});

        let (report, said) = stack(photos.path());

        assert_eq!(report["photos_are_raw"], is_raw, "{file_type:?}");
        let has_note = said.contains("keep less of the stars' light and colour than RAW files");
        assert_eq!(has_note, !is_raw, "{said}");
    }
}

/// The clock was set back by two hours after the third frame, and only the names tell. Going by the times, the first
/// three frames were taken long after the others.
#[test]
fn nothing_is_left_out_if_the_order_may_be_wrong() {
    let photos = tempfile::tempdir().unwrap();
    let files = write_with(
        photos.path(),
        &[taken(30, 0.0)],
        FileType::Jpeg,
        |frame, details| {
            if frame >= 3 {
                details.clock = details.clock.map(|clock| clock - 7200.0);
            }
        },
    );

    let (report, _) = stack(photos.path());

    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
    assert_eq!(report["frames_left_out"], json!([]));
    assert_eq!(report["frames_used"].as_array().unwrap().len(), files.len());
}
