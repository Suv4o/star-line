//! Whether frames end up in the order they were taken, whatever is wrong with their names and their details.
//! Made-up nights are written with a known fault, and the report has to give the right order and say what
//! was found.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{fs, thread};

use made_up_sequences::{Camera, Details, FileType, MadeUpSequence, Star};
use serde_json::{Value, json};

mod command;

/// Twelve small frames of 30 seconds, 2.2 seconds apart. A star moves about a point from each to the next, so
/// no two are the same.
fn night() -> MadeUpSequence {
    MadeUpSequence {
        width: 48,
        height: 32,
        pole: (-500.0, 24.0),
        stars: vec![Star {
            distance: 520.0,
            angle: 0.0,
            colour: [0.8; 3],
        }],
        frames: 12,
        exposure_seconds: 30.0,
        dead_seconds: 2.2,
        ..Default::default()
    }
}

/// A name that says nothing about when a frame was taken.
fn shuffled(frame: u32) -> String {
    format!("photo {}", (frame * 7 + 5) % 12)
}

/// Stacks a folder and returns the report and what the command said.
#[track_caller]
fn stack(photos: &Path) -> (Value, String) {
    let out = tempfile::tempdir().unwrap();
    let output = stack_into(out.path(), photos);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {error}");
    let report = fs::read(out.path().join("report.json")).unwrap();
    (
        serde_json::from_slice(&report).unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn stack_into(out: &Path, photos: &Path) -> Output {
    Command::new(command::path())
        .args(["stack", "--on", "processor"])
        .args([photos, "--out".as_ref(), out])
        .output()
        .unwrap()
}

/// The names of files, as the report gives them.
fn names(files: &[PathBuf]) -> Value {
    let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
    files.iter().map(name).collect()
}

/// Writes a night with these changes to its details, stacks it, and checks that its frames were used in the
/// order they were taken. Returns the report and the names in that order.
#[track_caller]
fn report_in_order(
    night: &MadeUpSequence,
    file_type: FileType,
    change: impl Fn(u32, &mut Details),
) -> (Value, Value) {
    let photos = tempfile::tempdir().unwrap();
    let files = night.write_with(photos.path(), file_type, change).unwrap();
    let (report, _) = stack(photos.path());
    let names = names(&files);
    assert_eq!(report["frames_used"], names);
    (report, names)
}

/// The same, but only returns what the report says about the order.
#[track_caller]
fn assert_in_order(
    night: &MadeUpSequence,
    file_type: FileType,
    change: impl Fn(u32, &mut Details),
) -> Value {
    report_in_order(night, file_type, change).0["order"].clone()
}

/// Checks that a number in the report is about right.
#[track_caller]
fn assert_about(found: &Value, expected: f64) {
    let number = found.as_f64();
    let number = number.unwrap_or_else(|| panic!("{found} for {expected}"));
    assert!((number - expected).abs() < 0.01, "{number} for {expected}");
}

#[test]
fn names_do_not_matter_if_the_photos_say_when_they_were_taken() {
    for file_type in [FileType::Raw, FileType::Jpeg, FileType::Tiff16] {
        let order = assert_in_order(&night(), file_type, |frame, details| {
            details.name = shuffled(frame);
        });

        assert_eq!(order["from"], "capture_time", "{file_type:?}");
        // The clock could have been changed during the night, and nothing would show it.
        assert_eq!(order["sure"], false, "{file_type:?}");
        assert_eq!(order["doubts"], json!(["unconfirmed"]), "{file_type:?}");
    }
}

/// What a camera with counters writes, as Nikon's do.
fn counted(frame: u32, details: &mut Details) {
    details.shutter_count = Some(48_211 + frame);
    details.file_number = Some((101, 2301 + frame as u16));
    details.serial_number = Some(SERIAL_NUMBER);
}

const SERIAL_NUMBER: &str = "6054321";

#[test]
fn capture_times_are_checked_against_the_cameras_counters() {
    let counters = json!(["shutter_count", "file_numbers"]);
    // Adobe's converter keeps the camera's note in another place.
    for (file_type, converted) in [
        (FileType::Raw, false),
        (FileType::Raw, true),
        (FileType::Jpeg, false),
    ] {
        let order = assert_in_order(&night(), file_type, |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
            details.converted = converted;
        });

        assert_eq!(order["from"], "capture_time");
        assert_eq!(order["confirmed_by"], counters, "{file_type:?} {converted}");
        assert_eq!(order["sure"], true);
    }

    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        counted(frame, details);
        details.name = shuffled(frame);
        details.big_end_first = true;
    });
    assert_eq!(order["confirmed_by"], counters);

    let order = assert_in_order(&night(), FileType::Jpeg, |_, _| {});
    assert_eq!(order["confirmed_by"], json!(["file_names"]));
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
    });
    assert_eq!(order["confirmed_by"], json!([]));
}

/// Four frames in every second.
fn quick_night() -> MadeUpSequence {
    MadeUpSequence {
        exposure_seconds: 0.2,
        dead_seconds: 0.05,
        ..night()
    }
}

#[test]
fn frames_in_the_same_second_are_told_apart() {
    let by_fractions = assert_in_order(&quick_night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
    });
    assert_eq!(by_fractions["from"], "capture_time");
    assert_eq!(by_fractions["doubts"], json!(["unconfirmed"]));

    let by_counters = assert_in_order(&quick_night(), FileType::Jpeg, |frame, details| {
        counted(frame, details);
        details.sub_seconds = false;
        details.name = shuffled(frame);
    });
    assert_eq!(by_counters["from"], "capture_time");
    assert_eq!(by_counters["sure"], true);

    // Some programs keep the fractions in some files and lose them in others.
    let by_both = assert_in_order(&quick_night(), FileType::Jpeg, |frame, details| {
        counted(frame, details);
        details.sub_seconds = frame % 2 == 0;
        details.name = shuffled(frame);
    });
    assert_eq!(by_both["from"], "capture_time");
    assert_eq!(by_both["sure"], true);
}

#[test]
fn frames_that_only_their_names_tell_apart_leave_a_doubt() {
    let order = assert_in_order(&quick_night(), FileType::Jpeg, |frame, details| {
        details.sub_seconds = false;
        // As numbers they are in order, letter by letter they aren't.
        details.name = format!("photo {}", frame + 1);
    });

    assert_eq!(order["from"], "capture_time");
    assert_eq!(order["sure"], false);
    assert_eq!(order["doubts"], json!(["same_time"]));
}

/// 1 January 2012, as cameras of that time start with, in seconds before the made-up night.
const LONG_AGO: f64 = 379_540_800.0;

#[test]
fn the_shutter_count_takes_over_when_the_clock_was_set_back() {
    for back in [LONG_AGO, 3600.0] {
        let (report, names) = report_in_order(&night(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - back);
            }
        });

        let order = &report["order"];
        assert_eq!(order["from"], "shutter_count");
        assert_eq!(order["confirmed_by"], json!(["file_numbers"]));
        assert_eq!(order["sure"], true);
        let changes = report["clock_changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0]["between"], json!([names[6], names[7]]));
        assert_about(&changes[0]["seconds"], -back);
    }
}

#[test]
fn a_clock_that_was_reset_and_put_right_changed_twice() {
    let (report, names) = report_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        if (4..9).contains(&frame) {
            details.clock = details.clock.map(|clock| clock - LONG_AGO);
        }
    });

    assert_eq!(report["order"]["from"], "shutter_count");
    assert_eq!(report["order"]["sure"], true);
    let changes = report["clock_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(changes[0]["between"], json!([names[3], names[4]]));
    assert_about(&changes[0]["seconds"], -LONG_AGO);
    assert_eq!(changes[1]["between"], json!([names[8], names[9]]));
    assert_about(&changes[1]["seconds"], LONG_AGO);
}

#[test]
fn counters_and_times_that_contradict_each_other_leave_a_doubt() {
    let (report, _) = report_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.file_number = None;
        details.clock = Some(f64::from(frame * 7 % 12) * 32.2);
    });
    assert_eq!(report["order"]["from"], "shutter_count");
    assert_eq!(report["order"]["sure"], false);
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));

    // Two against one.
    let (report, _) = report_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.shutter_count = Some(100 + frame * 7 % 12);
    });
    assert_eq!(report["order"]["from"], "capture_time");
    assert_eq!(report["order"]["confirmed_by"], json!(["file_numbers"]));
    assert_eq!(report["order"]["sure"], false);
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
}

#[test]
fn counters_that_contradict_each_other_leave_a_doubt() {
    let photos = tempfile::tempdir().unwrap();
    night()
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.shutter_count = Some(100 + frame * 7 % 12);
            details.clock = None;
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["order"]["sure"], false);
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
}

/// A clock is set now and then, but not all the time.
#[test]
fn a_clock_that_keeps_going_back_leaves_a_doubt() {
    let night = MadeUpSequence {
        frames: 32,
        ..night()
    };
    for (times, sure) in [(1, true), (3, true), (4, false)] {
        let order = assert_in_order(&night, FileType::Raw, |frame, details| {
            counted(frame, details);
            details.file_number = None;
            let set_back = f64::from((frame / 6).min(times)) * 3600.0;
            details.clock = details.clock.map(|clock| clock - set_back);
        });
        assert_eq!(order["from"], "shutter_count");
        assert_eq!(order["sure"], sure, "set back {times} times");
    }
}

#[test]
fn a_few_test_shots_after_setting_the_clock_leave_no_doubt() {
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        let test_shots = if frame >= 7 { 20 } else { 0 };
        counted(frame + test_shots, details);
        if frame >= 7 {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert_eq!(order["from"], "shutter_count");
    assert_eq!(order["sure"], true);
}

/// Two bodies of one model don't look like two if a program has removed their serial numbers.
#[test]
fn two_shutter_counts_in_one_night_leave_a_doubt() {
    // The count and the file number of the other one, and how much later it started.
    for (count, file, later) in [
        (4000, 4000, 7.0),    // side by side
        (1060, 4700, 7.0),    // the same, and their counts are close by chance
        (4000, 1012, 386.4),  // one after the other
        (9000, 1012, 4000.0), // the same, an hour later
    ] {
        let photos = tempfile::tempdir().unwrap();
        for (name, count, file, later) in [("left", 1000, 1000, 0.0), ("right", count, file, later)]
        {
            night()
                .write_with(photos.path(), FileType::Raw, |frame, details| {
                    details.shutter_count = Some(count + frame);
                    details.file_number = Some((101, file + frame as u16));
                    details.name = format!("{name} {frame}");
                    details.clock = details.clock.map(|clock| clock + later);
                })
                .unwrap();
        }
        let (report, _) = stack(photos.path());
        assert_eq!(
            report["order"]["doubts"],
            json!(["contradiction"]),
            "{count}"
        );
    }

    // One camera took many photos in between, over an hour and a half.
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        let others = if frame >= 7 { 200 } else { 0 };
        counted(frame + others, details);
        let later = f64::from(others) * 32.2;
        details.clock = details.clock.map(|clock| clock + later);
    });
    assert_eq!(order["sure"], true);

    // It goes on with other file numbers after its memory card was changed.
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        if frame >= 7 {
            details.file_number = Some((102, 6000 + frame as u16));
        }
    });
    assert_eq!(order["sure"], true);
}

/// Some programs lose the camera's note. One such photo must not switch off the check for all the others.
#[test]
fn a_photo_without_counters_does_not_hide_that_the_clock_was_set_back() {
    let night = MadeUpSequence {
        frames: 32,
        ..night()
    };
    for back in [LONG_AGO, 3600.0] {
        for without in [0, 4, 19, 20, 31] {
            let order = assert_in_order(&night, FileType::Raw, |frame, details| {
                counted(frame, details);
                details.name = format!("photo {}", (frame * 7 + 5) % 32);
                if frame >= 20 {
                    details.clock = details.clock.map(|clock| clock - back);
                }
                if frame == without {
                    details.shutter_count = None;
                    details.file_number = None;
                }
            });
            assert_eq!(order["from"], "shutter_count", "without {without}");
            assert_eq!(order["doubts"], json!(["incomplete"]));
        }
    }
}

/// Where only the clock says when a photo was taken, the clock may be wrong.
#[test]
fn photos_without_counters_are_only_certain_if_their_names_agree() {
    let night = MadeUpSequence {
        frames: 32,
        ..night()
    };
    let lost = |details: &mut Details| {
        details.shutter_count = None;
        details.file_number = None;
    };
    // Those at the end lost their counters, and their clock was set back.
    for back in [0.0, 900.0, 3600.0, LONG_AGO] {
        for without in [1, 3, 15] {
            let change = |frame: u32, details: &mut Details| {
                counted(frame, details);
                if frame >= 32 - without {
                    lost(details);
                    details.clock = details.clock.map(|clock| clock - back);
                }
            };
            let order = assert_in_order(&night, FileType::Raw, change);
            let is_right = back == 0.0;
            assert_eq!(order["sure"], is_right, "{without} are {back} s behind");

            let photos = tempfile::tempdir().unwrap();
            night
                .write_with(photos.path(), FileType::Raw, |frame, details| {
                    change(frame, details);
                    details.name = format!("photo {}", (frame * 7 + 5) % 32);
                })
                .unwrap();
            let (report, _) = stack(photos.path());
            assert_eq!(report["order"]["from"], "capture_time");
            assert_eq!(report["order"]["doubts"], json!(["incomplete"]));
        }
    }

    // In the same second, only the names tell them apart.
    let order = assert_in_order(&quick_night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.sub_seconds = false;
        if frame == 5 {
            lost(details);
        }
    });
    assert_eq!(order["doubts"], json!(["same_time"]));

    // Counters tell the others apart.
    let order = assert_in_order(&night, FileType::Raw, |frame, details| {
        counted(frame, details);
        match frame {
            5 => lost(details),
            9 => details.clock = details.clock.map(|clock| clock - 32.2),
            _ => {}
        }
    });
    assert_eq!(order["sure"], true);
}

#[test]
fn file_numbers_help_where_the_shutter_count_is_missing() {
    let kinds: [fn(u32, &mut Details); 3] = [
        |_, details| details.clock = None,
        |frame, details| {
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - 600.0);
            }
        },
        |_, details| details.sub_seconds = false,
    ];
    for (night, change) in [night(), night(), quick_night()].iter().zip(kinds) {
        let order = assert_in_order(night, FileType::Raw, |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
            change(frame, details);
            if frame == 5 {
                details.shutter_count = None;
            }
        });
        assert_eq!(order["sure"], true, "{order}");
    }
}

/// The photos were renamed in the order of their wrong times.
#[test]
fn even_a_few_counters_can_contradict_times_and_names() {
    let photos = tempfile::tempdir().unwrap();
    night()
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            if frame % 3 == 0 {
                counted(frame, details);
            }
            details.name = format!("photo {:02}", (frame + 5) % 12);
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - 3600.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["order"]["confirmed_by"], json!(["file_names"]));
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
    assert_eq!(report["order"]["sure"], false);
}

#[test]
fn even_a_few_counters_can_contradict_the_order() {
    let photos = tempfile::tempdir().unwrap();
    night()
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
            if frame % 3 != 0 {
                details.shutter_count = None;
                details.file_number = None;
            }
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - 3600.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
}

#[test]
fn frames_without_a_time_are_placed_by_the_shutter_count() {
    let some = assert_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.name = shuffled(frame);
        if frame % 5 == 1 {
            details.clock = None;
        }
    });
    assert_eq!(some["from"], "shutter_count");
    assert_eq!(
        some["confirmed_by"],
        json!(["capture_time", "file_numbers"])
    );
    assert_eq!(some["sure"], true);

    let none = assert_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.name = shuffled(frame);
        details.clock = None;
    });
    assert_eq!(none["from"], "shutter_count");
    assert_eq!(none["confirmed_by"], json!(["file_numbers"]));
    assert_eq!(none["sure"], true);
}

#[test]
fn a_few_times_that_contradict_the_shutter_count_leave_a_doubt() {
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        details.file_number = None;
        // No two of them are next to each other.
        let time = f64::from(12 - frame) * 32.2;
        details.clock = (frame % 2 == 0 || frame == 11).then_some(time);
    });
    assert_eq!(order["from"], "shutter_count");
    assert_eq!(order["confirmed_by"], json!([]));
    assert_eq!(order["doubts"], json!(["contradiction"]));
}

/// The numbers of files when the camera starts again after 9999.
fn rolled_over(frame: u32) -> u16 {
    ((9994 + frame) % 9999 + 1) as u16
}

/// As after another memory card. The camera hasn't started again after 9999 then.
#[test]
fn a_jump_in_the_file_numbers_does_not_turn_the_order_around() {
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        let file = if frame < 7 { 2301 } else { 6000 } + frame as u16;
        details.file_number = Some((101, file));
        details.name = shuffled(frame);
        details.clock = None;
    });
    assert_eq!(order["from"], "file_numbers");
}

#[test]
fn without_times_and_a_shutter_count_file_numbers_decide() {
    assert_eq!([4, 5].map(rolled_over), [9999, 1]);

    // The camera starts a new folder then. Some programs only keep the number of the first.
    for folder_after in [102, 101] {
        let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
            let folder = if frame < 5 { 101 } else { folder_after };
            details.file_number = Some((folder, rolled_over(frame)));
            details.clock = None;
            details.name = shuffled(frame);
        });
        assert_eq!(order["from"], "file_numbers");
        assert_eq!(order["sure"], false);
        assert_eq!(order["doubts"], json!(["unconfirmed"]));
    }

    // Without the camera's note, its numbers are still in the names it gave the files.
    for end in ["", "-edited"] {
        let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
            details.clock = None;
            details.name = format!("_DSC{:04}{end}", rolled_over(frame));
        });
        assert_eq!(order["from"], "file_numbers");
        assert_eq!(order["doubts"], json!(["unconfirmed"]));
    }

    // They start again in every new folder if the camera is set up that way.
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        details.file_number = Some((101 + frame as u16 / 4, 1 + frame as u16 % 4));
        details.clock = None;
        details.name = shuffled(frame);
    });
    assert_eq!(order["from"], "file_numbers");
}

#[test]
fn without_anything_else_names_decide() {
    for file_type in [FileType::Tiff16, FileType::Jpeg] {
        let order = assert_in_order(&night(), file_type, |frame, details| {
            details.clock = None;
            details.name = format!("night {}", frame + 1);
        });

        assert_eq!(order["from"], "file_names");
        assert_eq!(order["sure"], false);
        assert_eq!(order["doubts"], json!(["unconfirmed"]));
    }
}

#[test]
fn a_few_frames_without_a_time_do_not_spoil_the_order() {
    let without = |frame: u32| frame == 3 || frame == 8;

    // Where the names agree with the times, they also place the others.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        if without(frame) {
            details.clock = None;
        }
    });
    assert_eq!(order["from"], "capture_time");
    assert_eq!(order["sure"], false);
    assert_eq!(order["doubts"], json!(["incomplete"]));

    // Where they don't, the others go to the end.
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            details.name = shuffled(frame);
            if without(frame) {
                details.clock = None;
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    let places = [0, 1, 2, 4, 5, 6, 7, 9, 10, 11, 3, 8];
    let mut expected = places.map(|place: usize| files[place].clone());
    expected[10..].sort(); // "photo 2" and "photo 1"
    assert_eq!(report["frames_used"], names(&expected));
    assert_eq!(report["order"]["from"], "capture_time");
    assert_eq!(report["order"]["doubts"], json!(["incomplete"]));
}

#[test]
fn names_do_not_decide_against_the_times_that_are_known() {
    let with_time = |frame: u32| frame.is_multiple_of(2) || frame == 11;
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            details.name = shuffled(frame);
            details.clock = details.clock.filter(|_| with_time(frame));
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    let places = [0, 2, 4, 6, 8, 10, 11];
    let expected = places.map(|place: usize| files[place].clone());
    let used = report["frames_used"].as_array().unwrap();
    assert_eq!(json!(used[..7]), names(&expected));
    assert_eq!(report["order"]["doubts"], json!(["incomplete"]));

    // Fewer than half aren't enough to go by.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = format!("night {}", frame + 1);
        details.clock = (frame < 5).then_some(f64::from(12 - frame) * 32.2);
    });
    assert_eq!(order["from"], "file_names");
    assert_eq!(order["doubts"], json!(["unconfirmed"]));
}

/// A camera whose clock was never set can write zeros.
#[test]
fn a_date_of_zeros_is_no_date() {
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |_, _| {})
        .unwrap();
    let mut photo = fs::read(&files[4]).unwrap();
    let date = b"2024:01:10 20:";
    let at = photo.windows(date.len()).position(|part| part == date);
    photo[at.unwrap()..][..date.len()].copy_from_slice(b"0000:00:00 00:");
    fs::write(&files[4], photo).unwrap();

    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));
    assert_eq!(report["order"]["doubts"], json!(["incomplete"]));
}

/// Photos that a program has exported keep their time, but not the camera's counters.
#[test]
fn names_only_overrule_capture_times_that_cannot_be_right() {
    let named = |frame| format!("_DSC{:04}", 2301 + frame);
    // A camera's names are enough even for a few frames.
    let few = MadeUpSequence {
        frames: 7,
        ..night()
    };
    let order = assert_in_order(&few, FileType::Jpeg, |frame, details| {
        details.name = named(frame);
        if frame >= 3 {
            details.clock = details.clock.map(|clock| clock - LONG_AGO);
        }
    });
    assert_eq!(order["from"], "file_numbers");
    assert_eq!(order["doubts"], json!(["contradiction"]));

    // The clock was set back twice.
    let long = MadeUpSequence {
        frames: 24,
        ..night()
    };
    let order = assert_in_order(&long, FileType::Jpeg, |frame, details| {
        details.name = named(frame);
        let times = f64::from(frame / 9);
        details.clock = details.clock.map(|clock| clock - times * LONG_AGO);
    });
    assert_eq!(order["from"], "file_numbers");
    assert_eq!(order["doubts"], json!(["contradiction"]));

    // Twelve frames take six minutes. Set back by one of them, frames seem to overlap.
    for back in [LONG_AGO, 70.0] {
        let (report, _) = report_in_order(&night(), FileType::Jpeg, |frame, details| {
            details.name = named(frame);
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - back);
            }
        });
        assert_eq!(report["order"]["from"], "file_numbers");
        assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
        assert_about(&report["clock_changes"][0]["seconds"], -back);
    }

    // An hour is possible: the photographer may have started numbering again and then renamed the photos.
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            details.name = named(frame);
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - 3600.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    let by_time = [&files[7..], &files[..7]].concat();
    assert_eq!(report["frames_used"], names(&by_time));
    assert_eq!(report["order"]["from"], "capture_time");
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));
}

#[test]
fn names_that_are_only_partly_the_cameras_lose_no_frame() {
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.clock = None;
        details.name = match frame {
            11 => "the last one".to_owned(),
            _ => format!("_DSC{:04}", 2301 + frame),
        };
    });
    assert_eq!(order["from"], "file_names");
}

/// Two shoots with a new memory card for each: the times are right, although the names start again.
#[test]
fn names_do_not_overrule_times_that_are_only_days_apart() {
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            let is_second = frame >= 6;
            details.name = format!("_DSC{:04}", if is_second { frame } else { 101 + frame });
            if is_second {
                details.clock = details.clock.map(|clock| clock + 2.0 * 86_400.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));
    assert_eq!(report["order"]["doubts"], json!(["contradiction"]));

    // Names that go on confirm the times.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        if frame >= 6 {
            details.clock = details.clock.map(|clock| clock + 2.0 * 86_400.0);
        }
    });
    assert_eq!(order["sure"], true);
}

#[test]
fn different_words_confirm_nothing() {
    let night = MadeUpSequence {
        frames: 24,
        ..night()
    };
    let order = assert_in_order(&night, FileType::Jpeg, |frame, details| {
        let part = ["evening", "midnight", "dawn"][frame as usize / 8];
        details.name = format!("{part} {}", frame % 8 + 1);
    });
    assert_eq!(order["doubts"], json!(["unconfirmed"]));

    // They don't say where a photo without counters belongs either.
    let photos = tempfile::tempdir().unwrap();
    night
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            let part = ["evening", "midnight", "dawn"][frame as usize / 8];
            details.name = format!("{part} {}", frame % 8 + 1);
            if frame < 16 {
                counted(frame, details);
            } else {
                details.clock = details.clock.map(|clock| clock - 3600.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["order"]["doubts"], json!(["incomplete"]));
}

/// A photographer may rename a few photos. The others still confirm the times.
#[test]
fn a_photo_with_another_name_does_not_switch_off_the_check() {
    let night = MadeUpSequence {
        frames: 24,
        ..night()
    };
    for back in [0.0, 3600.0] {
        let photos = tempfile::tempdir().unwrap();
        night
            .write_with(photos.path(), FileType::Jpeg, |frame, details| {
                details.name = match frame {
                    3 => "best".to_owned(),
                    _ => format!("_DSC{:04}", 2301 + frame),
                };
                if frame >= 15 {
                    details.clock = details.clock.map(|clock| clock - back);
                }
            })
            .unwrap();
        let (report, _) = stack(photos.path());
        assert_eq!(report["order"]["sure"], back == 0.0);
    }

    // Nothing but the clock says that this one was first, or last.
    for other in [0, 23] {
        let order = assert_in_order(&night, FileType::Jpeg, |frame, details| {
            details.name = match frame {
                _ if frame == other => "best".to_owned(),
                _ => format!("_DSC{:04}", 2301 + frame),
            };
        });
        assert_eq!(order["doubts"], json!(["unconfirmed"]));
    }
}

/// Other names are only trusted if there are enough of them that it can't be by chance.
#[test]
fn other_names_overrule_capture_times_only_for_eight_frames_or_more() {
    for (frames, from) in [(8, "file_names"), (7, "capture_time")] {
        let photos = tempfile::tempdir().unwrap();
        let night = MadeUpSequence { frames, ..night() };
        let files = night
            .write_with(photos.path(), FileType::Jpeg, |frame, details| {
                details.name = format!("night {}", frame + 1);
                if frame >= 3 {
                    details.clock = details.clock.map(|clock| clock - LONG_AGO);
                }
            })
            .unwrap();
        let (report, _) = stack(photos.path());
        assert_eq!(report["order"]["from"], from);
        assert_eq!(report["order"]["sure"], false);
        let expected = match from {
            "file_names" => files,
            _ => [&files[3..], &files[..3]].concat(),
        };
        assert_eq!(report["frames_used"], names(&expected));
    }
}

/// Without counters or names to go by, nobody can tell whether the clock was changed.
#[test]
fn a_night_that_seems_to_take_longer_than_a_day_leaves_a_doubt() {
    let photos = tempfile::tempdir().unwrap();
    night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            details.name = shuffled(frame);
            if frame >= 7 {
                details.clock = details.clock.map(|clock| clock - LONG_AGO);
            }
        })
        .unwrap();
    let (report, said) = stack(photos.path());
    assert_eq!(report["order"]["from"], "capture_time");
    assert_eq!(report["order"]["doubts"], json!(["too_far_apart"]));
    assert!(said.contains("more than a day"), "{said}");
}

#[test]
fn frames_that_overlap_leave_a_doubt() {
    // Without fractions of a second, times are up to a second off.
    for (exposure, doubts) in [
        (40.0, json!(["overlap"])),
        (34.5, json!(["overlap"])),
        (33.0, json!(["unconfirmed"])),
    ] {
        let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
            details.name = shuffled(frame);
            details.exposure_seconds = Some(exposure);
        });

        assert_eq!(order["from"], "capture_time");
        assert_eq!(order["doubts"], doubts, "{exposure} seconds");
    }
}

#[test]
fn the_end_of_summer_time_does_not_change_the_order() {
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
        let is_winter = frame >= 5;
        details.time_zone = Some(if is_winter { "+01:00" } else { "+02:00" });
        if is_winter {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert_eq!(order["from"], "capture_time");
    assert_eq!(order["doubts"], json!(["unconfirmed"]));

    // West of Greenwich too.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
        let is_winter = frame >= 5;
        details.time_zone = Some(if is_winter { "-04:30" } else { "-03:30" });
        if is_winter {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert_eq!(order["doubts"], json!(["unconfirmed"]));
}

/// Summer time is never two hours. One of these photos has been changed, and nobody knows what is right.
#[test]
fn a_photo_from_a_different_time_zone_leaves_a_doubt() {
    let zones = |frame, details: &mut Details| {
        details.time_zone = Some(if frame == 8 { "+00:00" } else { "+02:00" });
    };
    let order = assert_in_order(&night(), FileType::Jpeg, zones);
    assert_eq!(order["doubts"], json!(["incomplete"]));
    let order = assert_in_order(&night(), FileType::Raw, |frame, details| {
        counted(frame, details);
        zones(frame, details);
    });
    assert_eq!(order["sure"], true);
}

/// Then an hour is missing between it and the others, or not. Nobody knows.
#[test]
fn a_photo_without_a_time_zone_has_no_time_if_summer_time_ended() {
    let photos = tempfile::tempdir().unwrap();
    let mut files = night()
        .write_with(photos.path(), FileType::Jpeg, |frame, details| {
            details.name = shuffled(frame);
            let is_winter = frame >= 5;
            details.time_zone = match frame {
                8 => None,
                _ if is_winter => Some("+01:00"),
                _ => Some("+02:00"),
            };
            if is_winter {
                details.clock = details.clock.map(|clock| clock - 3600.0);
            }
        })
        .unwrap();
    let (report, _) = stack(photos.path());
    let without = files.remove(8);
    files.push(without);
    assert_eq!(report["frames_used"], names(&files));
    assert_eq!(report["order"]["doubts"], json!(["incomplete"]));

    // In the same time zone it doesn't matter.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
        details.time_zone = (frame != 8).then_some("+02:00");
    });
    assert_eq!(order["doubts"], json!(["unconfirmed"]));
}

/// Copies a photo to another name in the same folder.
fn copy(photo: &Path, name: &str) {
    fs::copy(photo, photo.with_file_name(name)).unwrap();
}

#[test]
fn a_duplicate_is_used_once() {
    // With counters, with nothing but a time, and without any details.
    type Change = fn(u32, &mut Details);
    let kinds: [(FileType, Change); 3] = [
        (FileType::Raw, counted),
        (FileType::Jpeg, |_, _| {}),
        (FileType::Tiff16, |_, details| details.clock = None),
    ];
    for (file_type, change) in kinds {
        let photos = tempfile::tempdir().unwrap();
        let files = night()
            .write_with(photos.path(), file_type, change)
            .unwrap();
        let end = files[0].extension().unwrap().to_str().unwrap();
        copy(&files[2], &format!("frame-0003 copy.{end}"));
        copy(&files[2], &format!("frame-0003 (2).{end}"));
        copy(&files[6], &format!("Copy of frame-0007.{end}"));

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_used"], names(&files), "{file_type:?}");
        let left_out = |file: &str, of: &str| {
            let (file, of) = (format!("{file}.{end}"), format!("{of}.{end}"));
            json!({ "file": file, "reason": "same_frame", "as": of })
        };
        assert_eq!(
            report["frames_left_out"],
            json!([
                left_out("Copy of frame-0007", "frame-0007"),
                left_out("frame-0003 (2)", "frame-0003"),
                left_out("frame-0003 copy", "frame-0003"),
            ]),
            "{file_type:?}"
        );
        assert!(said.contains("show the same as another: 3 "), "{said}");
    }
}

/// Large files are only read in parts at first. These differ in their last byte.
#[test]
fn photos_that_are_nearly_the_same_are_both_used() {
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |_, _| {})
        .unwrap();
    let photo = fs::read(&files[2]).unwrap();
    for (name, last) in [("frame-0003.jpg", 0), ("frame-0003b.jpg", 1)] {
        let padded = [&photo[..], &[0; 100_000], &[last]].concat();
        fs::write(photos.path().join(name), padded).unwrap();
    }
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"].as_array().unwrap().len(), 13);
    assert_eq!(report["frames_left_out"], json!([]));
}

#[test]
fn the_best_of_several_duplicates_is_used() {
    // Copying one stopped halfway, and another was edited and is larger now.
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Raw, counted)
        .unwrap();
    let photo = fs::read(&files[4]).unwrap();
    fs::write(photos.path().join("5.dng"), &photo[..photo.len() - 500]).unwrap();
    let edited = [&fs::read(&files[6]).unwrap()[..], &[0; 500]].concat();
    fs::write(photos.path().join("frame-0007-Edit.dng"), edited).unwrap();
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));
    let left_out = json!([
        { "file": "5.dng", "reason": "same_frame", "as": "frame-0005.dng" },
        { "file": "frame-0007-Edit.dng", "reason": "same_frame", "as": "frame-0007.dng" },
    ]);
    assert_eq!(report["frames_left_out"], left_out);

    // All were copied.
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |_, _| {})
        .unwrap();
    for file in &files {
        let name = file.file_name().unwrap().to_str().unwrap();
        copy(file, &format!("Copy of {name}"));
    }
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));

    // A name that doesn't go with the others would only confuse their order.
    let photos = tempfile::tempdir().unwrap();
    let files = night()
        .write_with(photos.path(), FileType::Jpeg, |_, _| {})
        .unwrap();
    copy(&files[4], "best.jpg");
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));
    assert_eq!(report["order"]["sure"], true);

    // The same photos, exported twice.
    let photos = tempfile::tempdir().unwrap();
    let write = |file_type| {
        let files = night().write_with(photos.path(), file_type, counted);
        files.unwrap()
    };
    write(FileType::Jpeg);
    let files = write(FileType::Tiff16);
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"], names(&files));
}

#[test]
fn a_counter_that_stands_still_makes_no_duplicates() {
    let order = assert_in_order(&night(), FileType::Raw, |_, details| {
        details.shutter_count = Some(7);
        details.file_number = Some((100, 1));
    });
    assert_eq!(order["from"], "capture_time");
}

#[test]
fn a_raw_file_is_used_rather_than_the_dng_made_from_it() {
    let photos = tempfile::tempdir().unwrap();
    let converted = night()
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.converted = true;
            details.name = format!("{}-converted", frame + 1);
        })
        .unwrap();
    let mut originals = night()
        .write_with(photos.path(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.name = format!("from the camera {}", frame + 1);
        })
        .unwrap();
    for file in &mut originals {
        let nef = file.with_extension("NEF");
        fs::rename(&file, &nef).unwrap();
        *file = nef;
    }
    copy(&converted[2], "3-converted copy.dng");

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&originals));
    assert_eq!(report["order"]["sure"], true);
    let mut expected: Vec<_> = converted.into_iter().zip(&originals).collect();
    expected.insert(
        3,
        (photos.path().join("3-converted copy.dng"), &originals[2]),
    );
    let expected: Value = expected
        .iter()
        .map(|(file, of)| {
            let [file, of] = [file, *of].map(|file| file.file_name().unwrap().to_str().unwrap());
            json!({ "file": file, "reason": "same_frame", "as": of })
        })
        .collect();
    assert_eq!(report["frames_left_out"], expected);
}

const OTHER_SERIAL_NUMBER: &str = "7098765";

#[test]
fn two_cameras_are_kept_apart() {
    // The serial number is in the camera's note, or where Adobe's converter or the Exif standard puts it.
    let raw: fn(u32, &mut Details) = counted;
    let converted: fn(u32, &mut Details) = |frame, details| {
        counted(frame, details);
        details.converted = true;
        details.shutter_count = None;
        details.file_number = None;
    };
    let exported: fn(u32, &mut Details) = |_, details| details.serial_number = Some(SERIAL_NUMBER);
    for (file_type, change) in [
        (FileType::Raw, raw),
        (FileType::Raw, converted),
        (FileType::Jpeg, exported),
    ] {
        // One remote control released two cameras of one model, and the other one took fewer photos.
        let photos = tempfile::tempdir().unwrap();
        let files = night()
            .write_with(photos.path(), file_type, |frame, details| {
                change(frame, details);
                details.name = format!("{} left", frame + 1);
            })
            .unwrap();
        let other_night = MadeUpSequence {
            frames: 5,
            ..night()
        };
        let others = other_night
            .write_with(photos.path(), file_type, |frame, details| {
                change(frame, details);
                details.name = format!("{} right", frame + 1);
                details.serial_number = Some(OTHER_SERIAL_NUMBER);
            })
            .unwrap();

        let (report, said) = stack(photos.path());

        assert_eq!(report["frames_used"], names(&files), "{file_type:?}");
        assert_eq!(report["order"]["sure"], true, "{report}");
        let left_out = names(&others);
        let left_out = left_out.as_array().unwrap().iter();
        let left_out: Value = left_out
            .map(|file| json!({ "file": file, "reason": "other_camera" }))
            .collect();
        assert_eq!(report["frames_left_out"], left_out, "{file_type:?}");
        assert!(said.contains("another camera took them: 5 "), "{said}");
    }
}

#[test]
fn two_models_are_two_cameras_even_without_serial_numbers() {
    for (large, small) in [
        (("Some", "Large"), ("Some", "Small")),
        (("Some", "One"), ("Other", "One")),
    ] {
        let photos = tempfile::tempdir().unwrap();
        let night_from = |frames, (maker, model)| {
            let night = MadeUpSequence { frames, ..night() };
            night
                .write_with(photos.path(), FileType::Jpeg, |frame, details| {
                    details.name = format!("{} {maker} {model}", frame + 1);
                    (details.maker, details.model) = (Some(maker), Some(model));
                })
                .unwrap()
        };
        night_from(4, small);
        let files = night_from(6, large);

        let (report, _) = stack(photos.path());

        assert_eq!(report["frames_used"], names(&files));
        assert_eq!(report["frames_left_out"].as_array().unwrap().len(), 4);
    }
}

#[test]
fn of_two_cameras_with_as_many_photos_the_first_by_name_is_used() {
    for first in ["Large", "Small"] {
        let photos = tempfile::tempdir().unwrap();
        let mut written = ["Large", "Small"].map(|model| {
            let is_first = model == first;
            let files = night()
                .write_with(photos.path(), FileType::Jpeg, |frame, details| {
                    details.name = format!("{} {}", if is_first { "a" } else { "b" }, frame + 1);
                    details.model = Some(model);
                })
                .unwrap();
            (!is_first, files)
        });
        written.sort();
        let (report, _) = stack(photos.path());
        assert_eq!(report["frames_used"], names(&written[0].1));
    }
}

/// Files that we can't find details in. LibRaw still says which camera took them.
#[test]
fn cameras_that_only_libraw_tells_apart_are_never_mixed() {
    let photos = tempfile::tempdir().unwrap();
    let write = |model: &'static str, frames| {
        let night = MadeUpSequence {
            frames,
            camera: Camera {
                maker: "Canon",
                model,
                ..Default::default()
            },
            ..night()
        };
        let files = night
            .write_with(photos.path(), FileType::Raw, |frame, details| {
                details.name = format!("{} {model}", frame + 1);
            })
            .unwrap();
        for file in &files {
            let mut photo = fs::read(file).unwrap();
            assert_eq!(photo[..4], *b"II*\0");
            photo[2..4].copy_from_slice(b"??");
            fs::write(file, photo).unwrap();
        }
    };
    write("Canon EOS 6D", 3);
    let (report, _) = stack(photos.path());
    assert_eq!(report["frames_used"].as_array().unwrap().len(), 3);
    assert_eq!(report["order"]["sure"], false);

    write("Canon EOS R5", 2);
    let out = tempfile::tempdir().unwrap();
    let output = stack_into(out.path(), photos.path());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("1 Canon EOS R5.dng was taken with a Canon EOS R5"),
        "{error}"
    );
    assert!(error.contains("with a Canon EOS 6D"), "{error}");
}

/// Two bodies of one model, and one photo that lost the serial number.
#[test]
fn a_photo_that_may_be_from_another_camera_is_left_out_as_that() {
    let photos = tempfile::tempdir().unwrap();
    let night_from = |frames, serial: &'static str, unclear| {
        let night = MadeUpSequence { frames, ..night() };
        night
            .write_with(photos.path(), FileType::Raw, |frame, details| {
                counted(frame, details);
                details.name = format!("{} {}", frame + 1, serial.len());
                details.serial_number = (Some(frame) != unclear).then_some(serial);
            })
            .unwrap()
    };
    let others = night_from(1, "70987650", None);
    let mut files = night_from(6, SERIAL_NUMBER, Some(3));
    let unclear = files.remove(3);

    let (report, said) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&files));
    let file = |file: &Path| file.file_name().unwrap().to_str().unwrap().to_owned();
    let expected = json!([
        { "file": file(&others[0]), "reason": "other_camera" },
        { "file": file(&unclear), "reason": "maybe_other_camera" },
    ]);
    assert_eq!(report["frames_left_out"], expected);
    assert!(
        said.contains("another camera took them: 1 photo."),
        "{said}"
    );
    assert!(
        said.contains("another camera may have taken them: 1 photo."),
        "{said}"
    );
}

#[test]
fn cameras_that_most_photos_do_not_name_are_not_mixed_in() {
    let photos = tempfile::tempdir().unwrap();
    let night_from = |frames, name: &str, serial| {
        let night = MadeUpSequence { frames, ..night() };
        let files = night.write_with(photos.path(), FileType::Raw, |frame, details| {
            counted(frame, details);
            details.name = format!("{name} {frame}");
            details.serial_number = serial;
        });
        files.unwrap()
    };
    let files = night_from(6, "unclear", None);
    night_from(1, "left", Some(SERIAL_NUMBER));
    night_from(1, "right", Some(OTHER_SERIAL_NUMBER));

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&files));
    let left_out = json!([
        { "file": "left 0.dng", "reason": "maybe_other_camera" },
        { "file": "right 0.dng", "reason": "maybe_other_camera" },
    ]);
    assert_eq!(report["frames_left_out"], left_out);
}

/// Some programs lose what a photo says about its camera.
#[test]
fn a_photo_that_does_not_name_its_camera_belongs_to_the_only_one() {
    for file_type in [FileType::Jpeg, FileType::Raw] {
        let order = assert_in_order(&night(), file_type, |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
            match frame {
                3 => details.serial_number = None,
                6 => details.maker = None,
                8 => (details.maker, details.model, details.serial_number) = (None, None, None),
                _ => {}
            }
        });
        assert_eq!(order["sure"], true);
    }
}

#[test]
fn serial_numbers_are_kept_out_of_the_results() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    for (serial, name) in [(SERIAL_NUMBER, "left"), (OTHER_SERIAL_NUMBER, "right")] {
        night()
            .write_with(photos.path(), FileType::Raw, |frame, details| {
                counted(frame, details);
                details.serial_number = Some(serial);
                details.name = format!("{name} {frame}");
            })
            .unwrap();
    }

    let output = stack_into(out.path(), photos.path());

    assert!(output.status.success());
    let mut written = vec![output.stdout, output.stderr];
    for file in fs::read_dir(out.path()).unwrap() {
        written.push(fs::read(file.unwrap().path()).unwrap());
    }
    assert_eq!(written.len(), 4, "the picture and the report");
    for written in written {
        for serial in [SERIAL_NUMBER, OTHER_SERIAL_NUMBER] {
            let is_serial = |part: &[u8]| part == serial.as_bytes();
            assert!(!written.windows(serial.len()).any(is_serial));
        }
    }
}

/// The frames around a break, its whole length, the missing frames and the pause.
type Break<'a> = ([&'a Path; 2], Option<f64>, Option<u32>, Option<f64>);

#[track_caller]
fn assert_breaks(report: &Value, expected: &[Break]) {
    let found = report["breaks"].as_array().unwrap();
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (found, (between, seconds, missing, pause)) in found.iter().zip(expected) {
        assert_eq!(found["between"], names(&between.map(Path::to_owned)));
        assert_eq!(found["missing_frames"], json!(missing), "{found}");
        for (found, expected) in [
            (&found["seconds"], seconds),
            (&found["pause_seconds"], pause),
        ] {
            match expected {
                Some(expected) => assert_about(found, *expected),
                None => assert!(found.is_null(), "{found}"),
            }
        }
    }
}

/// Writes a night with these pauses, takes some of its frames away and stacks the rest. Returns all files.
fn stack_without(
    missing: &[usize],
    pauses: &[(u32, f64)],
    change: impl Fn(u32, &mut Details),
) -> (Value, String, Vec<PathBuf>) {
    let photos = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        pauses: pauses.to_vec(),
        ..night()
    };
    let files = night
        .write_with(photos.path(), FileType::Raw, change)
        .unwrap();
    for &frame in missing {
        fs::remove_file(&files[frame]).unwrap();
    }
    let (report, said) = stack(photos.path());
    (report, said, files)
}

#[test]
fn a_pause_is_told_from_missing_frames() {
    // A pause before frame 3, frames 6 and 7 missing, and a pause with a missing frame at frame 10.
    let (report, said, files) =
        stack_without(&[6, 7, 10], &[(3, 600.0), (10, 45.5)], |frame, details| {
            counted(frame, details);
            details.name = shuffled(frame);
        });

    let between = |before: usize, after: usize| [files[before].as_path(), &files[after]];
    // A frame takes 32.2 seconds.
    assert_breaks(
        &report,
        &[
            (between(2, 3), Some(632.2), Some(0), Some(600.0)),
            (between(5, 8), Some(96.6), Some(2), Some(0.0)),
            (between(9, 11), Some(109.9), Some(1), Some(45.5)),
        ],
    );
    assert_eq!(report["order"]["sure"], true);
    assert!(said.contains("2 pauses, 3 missing frames"), "{said}");
}

#[test]
fn a_regular_night_has_no_breaks() {
    let (report, _, _) = stack_without(&[], &[], |frame, details| {
        counted(frame, details);
        // A camera's own work between two frames takes a little longer now and then.
        let late = [0.0, 0.4, -0.3, 0.0, 0.8][frame as usize % 5];
        details.clock = details.clock.map(|clock| clock + late);
    });
    assert_breaks(&report, &[]);

    // Shorter exposures from the middle of the night on, as in the full moon's light.
    let (report, _, _) = stack_without(&[], &[], |frame, details| {
        counted(frame, details);
        if frame >= 6 {
            details.exposure_seconds = Some(8.0);
            details.clock = Some(6.0 * 32.2 + f64::from(frame - 6) * 10.2);
        }
    });
    assert_breaks(&report, &[]);

    // The camera takes a new folder and starts again after 9999.
    let (report, _, _) = stack_without(&[], &[], |frame, details| {
        counted(frame, details);
        details.file_number = Some((101 + u16::from(frame >= 5), rolled_over(frame)));
    });
    assert_breaks(&report, &[]);
}

#[test]
fn a_short_pause_is_reported_even_among_missing_frames() {
    let (report, _, files) = stack_without(&[], &[(3, 3.0), (7, 1.2)], counted);
    let between = |before: usize, after: usize| [files[before].as_path(), &files[after]];
    // The camera itself can take a second longer.
    assert_breaks(&report, &[(between(2, 3), Some(35.2), Some(0), Some(3.0))]);

    // Most steps have a missing frame, but they don't tell how long a step usually takes.
    let (report, _, files) = stack_without(&[1, 3, 5, 7], &[(10, 20.0)], counted);
    let between = |before: usize, after: usize| [files[before].as_path(), &files[after]];
    let missing = |before| (between(before, before + 2), Some(64.4), Some(1), Some(0.0));
    let pause = (between(9, 10), Some(52.2), Some(0), Some(20.0));
    assert_breaks(
        &report,
        &[missing(0), missing(2), missing(4), missing(6), pause],
    );
}

/// A clock that is put right isn't a pause of twelve years.
#[test]
fn a_clock_that_is_put_right_is_no_pause() {
    // It was wrong from the start.
    let (report, _, files) = stack_without(&[], &[], |frame, details| {
        counted(frame, details);
        if frame < 4 {
            details.clock = details.clock.map(|clock| clock - LONG_AGO);
        }
    });
    assert_eq!(report["order"]["sure"], true);
    assert_breaks(&report, &[]);
    let changes = report["clock_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["between"], names(&files[3..5]));
    assert_about(&changes[0]["seconds"], LONG_AGO);

    // It was an hour behind for a while, and setting it took two minutes. The hour at the end is a pause.
    let pauses = [(8, 120.0), (10, 3600.0)];
    let (report, _, files) = stack_without(&[], &pauses, |frame, details| {
        counted(frame, details);
        if (4..8).contains(&frame) {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    let changes = report["clock_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_about(&changes[1]["seconds"], 3720.0);
    let between = [files[9].as_path(), &files[10]];
    assert_breaks(&report, &[(between, Some(3632.2), Some(0), Some(3600.0))]);

    // Half an hour is a pause, even after the clock was set back by an hour.
    let (report, _, files) = stack_without(&[], &[(8, 1800.0)], |frame, details| {
        counted(frame, details);
        if frame >= 4 {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert_eq!(report["clock_changes"].as_array().unwrap().len(), 1);
    let between = [files[7].as_path(), &files[8]];
    assert_breaks(&report, &[(between, Some(1832.2), Some(0), Some(1800.0))]);
}

/// The first half of the photos is from three days before. The camera wasn't used in between.
#[test]
fn a_camera_that_rested_for_days_paused() {
    let days = 3.0 * 86_400.0;
    let (report, _, files) = stack_without(&[], &[(6, days)], counted);
    assert_eq!(report["clock_changes"], json!([]));
    let between = [files[5].as_path(), &files[6]];
    let pause = (between, Some(days + 32.2), Some(0), Some(days));
    assert_breaks(&report, &[pause]);

    // It isn't clear without a shutter count, but nobody waits twelve years.
    let (report, _, _) = stack_without(&[], &[(6, days)], |_, _| {});
    assert_eq!(report["clock_changes"], json!([]));
    let (report, _, _) = stack_without(&[], &[(6, LONG_AGO)], |_, _| {});
    assert_eq!(report["clock_changes"].as_array().unwrap().len(), 1);
    // In the meantime the camera took a lot of photos.
    let (report, _, _) = stack_without(&[], &[(6, LONG_AGO)], |frame, details| {
        counted(frame, details);
        if frame >= 6 {
            details.shutter_count = Some(60_000 + frame);
            details.file_number = Some((103, 4000 + frame as u16));
        }
    });
    assert_eq!(report["clock_changes"], json!([]));
}

#[test]
fn without_a_shutter_count_a_break_has_no_reason() {
    let (report, said, files) = stack_without(&[6, 7], &[(3, 600.0)], |_, _| {});

    let between = |before: usize, after: usize| [files[before].as_path(), &files[after]];
    assert_breaks(
        &report,
        &[
            (between(2, 3), Some(632.2), None, None),
            (between(5, 8), Some(96.6), None, None),
        ],
    );
    assert!(said.contains("2 pauses or missing frames"), "{said}");
}

#[test]
fn frames_are_missing_even_if_nobody_knows_when() {
    let (report, _, files) = stack_without(&[6, 7], &[(3, 600.0)], |frame, details| {
        counted(frame, details);
        details.clock = None;
    });
    let between = [files[5].as_path(), &files[8]];
    assert_breaks(&report, &[(between, None, Some(2), None)]);

    // The clock was set back while they were taken.
    let (report, _, files) = stack_without(&[6, 7], &[], |frame, details| {
        counted(frame, details);
        if frame >= 7 {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    let between = [files[5].as_path(), &files[8]];
    assert_breaks(&report, &[(between, None, Some(2), None)]);
    assert_about(&report["clock_changes"][0]["seconds"], -3600.0);
}

/// A photo that was deleted in the camera is counted, but the next one gets its file number. There is no file to
/// look for.
#[test]
fn a_photo_deleted_in_the_camera_is_not_missing() {
    let (report, _, files) = stack_without(&[], &[(6, 32.2)], |frame, details| {
        counted(frame, details);
        details.shutter_count = Some(48_211 + frame + u32::from(frame >= 6));
    });
    let between = [files[5].as_path(), &files[6]];
    assert_breaks(&report, &[(between, Some(64.4), Some(0), Some(32.2))]);
}

#[test]
fn the_command_says_where_the_order_comes_from() {
    let (_, said, _) = stack_without(&[], &[], counted);
    let sure = "Order: from the capture times, confirmed by the shutter count and the file numbers";
    assert!(said.contains(sure), "{said}");
    assert!(!said.contains("isn't certain"), "{said}");
    assert!(!said.contains("Breaks"), "{said}");

    let (_, said, _) = stack_without(&[], &[], |frame, details| {
        counted(frame, details);
        if frame >= 7 {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert!(said.contains("Order: from the shutter count"), "{said}");
    assert!(said.contains("clock was changed"), "{said}");
}

#[test]
fn the_command_points_out_every_kind_of_doubt() {
    let doubt = |file_type, change: fn(u32, &mut Details)| {
        let photos = tempfile::tempdir().unwrap();
        night()
            .write_with(photos.path(), file_type, change)
            .unwrap();
        let (_, said) = stack(photos.path());
        let line = said.lines().find(|line| line.contains("isn't certain"));
        line.unwrap_or_else(|| panic!("{said}")).to_owned()
    };

    let said = doubt(FileType::Jpeg, |_, details| details.clock = None);
    assert!(said.contains("comes from the file names alone"), "{said}");
    let said = doubt(FileType::Raw, |_, details| {
        details.clock = Some(5.0);
        details.exposure_seconds = Some(0.2);
    });
    assert!(said.contains("the same capture time"), "{said}");
    let said = doubt(FileType::Jpeg, |frame, details| {
        if frame == 4 {
            details.clock = None;
        }
    });
    assert!(said.contains("don't say enough about when"), "{said}");
    let said = doubt(FileType::Jpeg, |_, details| {
        details.exposure_seconds = Some(40.0);
    });
    assert!(said.contains("before the one before them ended"), "{said}");
    let said = doubt(FileType::Raw, |frame, details| {
        details.shutter_count = Some(100 + frame * 7 % 12);
    });
    assert!(said.contains("contradict"), "{said}");
}

/// Several faults at once, in nights that are drawn at random but are the same in every run. The order may be
/// wrong then, but the report must not call it certain.
#[test]
fn a_wrong_order_is_never_called_certain() {
    const NIGHTS: u64 = 300;
    let next = AtomicU64::new(0);
    let work = || {
        let mut certain = 0;
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            if number >= NIGHTS {
                return certain;
            }
            certain += u64::from(FaultyNight::draw(number).is_certain());
        }
    };
    let certain: u64 = thread::scope(|scope| {
        let workers = thread::available_parallelism().map_or(1, usize::from);
        let workers: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .sum()
    });
    // Otherwise this would pass without looking at any order.
    assert!(certain > NIGHTS / 4, "only {certain} are certain");
}

/// A night from one camera, and all that is wrong with it.
#[derive(Debug)]
struct FaultyNight {
    file_type: FileType,
    /// What is in the files, for each frame. Those without one were deleted.
    frames: Vec<Option<Details>>,
    /// The frames that are there twice.
    copied: Vec<usize>,
}

impl FaultyNight {
    fn draw(number: u64) -> Self {
        let mut dice = Dice(number);
        let count = 6 + dice.below(25) as usize;
        let first_file = [2301, 9990][dice.below(2) as usize];
        let has_counters = dice.below(3) > 0;
        let names = dice.below(6);
        let odd_one = dice.below(count as u64) as usize;
        let mut places: Vec<_> = (0..count).collect();
        for place in (1..count).rev() {
            places.swap(place, dice.below(place as u64 + 1) as usize);
        }

        let mut frames: Vec<_> = (0..count)
            .map(|frame| {
                let file = (first_file + frame - 1) % 9999 + 1;
                let by_camera = format!("_DSC{file:04}");
                let mut details = night().details(frame as u32);
                details.name = match names {
                    0 | 1 => by_camera,
                    2 => format!("photo {:02}", places[frame]),
                    3 => format!("{:08x}", Dice(number * 1000 + frame as u64).roll() as u32),
                    4 => format!(
                        "{} {frame:02}",
                        ["evening", "midnight", "dawn"][frame * 3 / count]
                    ),
                    _ if frame == odd_one => "best".to_owned(),
                    _ => by_camera,
                };
                details.serial_number = Some(SERIAL_NUMBER);
                if has_counters {
                    details.shutter_count = Some(48_211 + frame as u32);
                    let folder = 101 + u16::from(file < first_file);
                    details.file_number = Some((folder, file as u16));
                }
                details
            })
            .collect();

        for _ in 0..dice.below(3) {
            let pause = dice.below(20_000) as f64;
            change_from(&mut frames, &mut dice, pause);
        }
        for _ in 0..dice.below(4) {
            let most = [60, 3600, 86_400, 30 * 86_400, 12 * 365 * 86_400][dice.below(5) as usize];
            let change = dice.below(most) as f64 + 1.0;
            let sign = if dice.below(4) == 0 { 1.0 } else { -1.0 };
            change_from(&mut frames, &mut dice, sign * change);
        }
        let faults: [fn(&mut Details); 5] = [
            |details| details.clock = None,
            |details| details.shutter_count = None,
            |details| details.file_number = None,
            |details| (details.shutter_count, details.file_number) = (None, None),
            |details| details.sub_seconds = false,
        ];
        for _ in 0..dice.below(3) {
            let fault = faults[dice.below(5) as usize];
            // One, a few, or most of them, at the end or anywhere.
            let share = [1, count / 4, count - 2][dice.below(3) as usize];
            let is_at_the_end = dice.below(2) == 0;
            for lost in 0..share {
                let anywhere = dice.below(count as u64) as usize;
                fault(
                    &mut frames[if is_at_the_end {
                        count - 1 - lost
                    } else {
                        anywhere
                    }],
                );
            }
        }

        let mut frames: Vec<_> = frames.into_iter().map(Some).collect();
        for _ in 0..dice.below(3) {
            frames[dice.below(count as u64) as usize] = None;
        }
        let copied = (0..dice.below(3)).map(|_| dice.below(count as u64) as usize);
        let copied = copied.filter(|&frame| frames[frame].is_some()).collect();
        Self {
            file_type: [FileType::Raw, FileType::Jpeg][dice.below(2) as usize],
            copied,
            frames,
        }
    }

    /// Whether the report calls the order certain. Checks that it is right then, and that no photo vanishes.
    fn is_certain(&self) -> bool {
        let photos = tempfile::tempdir().unwrap();
        let night = MadeUpSequence {
            frames: self.frames.len() as u32,
            // High enough for the star to stay in the picture, or empty frames would count as duplicates.
            height: 64,
            pole: (-500.0, 56.0),
            ..night()
        };
        let files = night
            .write_with(photos.path(), self.file_type, |frame, details| {
                if let Some(faulty) = &self.frames[frame as usize] {
                    *details = faulty.clone();
                }
            })
            .unwrap();
        let mut taken = HashMap::new();
        for (frame, file) in files.iter().enumerate() {
            if self.frames[frame].is_none() {
                fs::remove_file(file).unwrap();
                continue;
            }
            let name = file.file_name().unwrap().to_str().unwrap();
            taken.insert(name.to_owned(), frame);
            if self.copied.contains(&frame) {
                let copied = format!("Copy of {name}");
                copy(file, &copied);
                taken.insert(copied, frame);
            }
        }

        let (report, _) = stack(photos.path());

        let used = report["frames_used"].as_array().unwrap();
        let left_out = report["frames_left_out"].as_array().unwrap();
        assert_eq!(used.len() + left_out.len(), taken.len(), "{self:#?}");
        let frame = |name: &Value| taken[name.as_str().unwrap()];
        let used: Vec<_> = used.iter().map(frame).collect();
        let line = report["time_line"].as_array().unwrap();
        assert_eq!(line.len(), taken.len(), "{self:#?}");
        let mut line: Vec<_> = line.iter().map(|photo| frame(&photo["file"])).collect();
        line.dedup(); // copies are next to what they show again
        let is_certain = report["order"]["sure"] == true;
        if is_certain {
            // Photos that look like test shots or stray frames aren't used, but they have their place too.
            let present = (0..self.frames.len()).filter(|&frame| self.frames[frame].is_some());
            let present: Vec<_> = present.collect();
            assert_eq!(line, present, "{self:#?}\n{}", report["order"]);
            assert!(used.is_sorted(), "{self:#?}\n{}", report["order"]);
        }
        is_certain
    }
}

/// Moves the clock by so many seconds, from any frame but the first to the end.
fn change_from(frames: &mut [Details], dice: &mut Dice, seconds: f64) {
    let start = 1 + dice.below(frames.len() as u64 - 1) as usize;
    for details in &mut frames[start..] {
        details.clock = details.clock.map(|clock| clock + seconds);
    }
}

/// Random numbers that are the same in every run (SplitMix64).
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.roll() % end
    }
}
