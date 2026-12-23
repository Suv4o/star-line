//! Whether frames end up in the order they were taken, whatever is wrong with their names and their details.
//! Made-up nights are written with a known fault, and the report has to give the right order and say what
//! was found.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use made_up_sequences::{Details, FileType, MadeUpSequence, Star};
use serde_json::{Value, json};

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
    Command::new(env!("CARGO_BIN_EXE_star-line"))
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
        assert_eq!(order["sure"], true, "{file_type:?}");
        assert_eq!(order["doubts"], json!([]), "{file_type:?}");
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

    let order = assert_in_order(&night(), FileType::Jpeg, |_, _| {});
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
    assert_eq!(by_fractions["sure"], true);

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

/// The numbers of files when the camera starts again after 9999.
fn rolled_over(frame: u32) -> u16 {
    ((9994 + frame) % 9999 + 1) as u16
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
    assert_eq!(order["doubts"], json!(["time_unknown"]));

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
    assert_eq!(report["order"]["doubts"], json!(["time_unknown"]));
}

/// Photos that a program has exported keep their time, but not the camera's counters.
#[test]
fn names_only_overrule_capture_times_that_cannot_be_right() {
    let named = |frame| format!("_DSC{:04}", 2301 + frame);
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
fn frames_that_overlap_leave_a_doubt() {
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
        details.exposure_seconds = Some(40.0);
    });

    assert_eq!(order["from"], "capture_time");
    assert_eq!(order["sure"], false);
    assert_eq!(order["doubts"], json!(["overlap"]));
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
    assert_eq!(order["sure"], true);

    // West of Greenwich too.
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        details.name = shuffled(frame);
        let is_winter = frame >= 5;
        details.time_zone = Some(if is_winter { "-04:30" } else { "-03:30" });
        if is_winter {
            details.clock = details.clock.map(|clock| clock - 3600.0);
        }
    });
    assert_eq!(order["sure"], true);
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
        // Two cameras of one model stood next to each other. The other one took fewer photos.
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
                details.clock = details.clock.map(|clock| clock + 7.0);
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
    let photos = tempfile::tempdir().unwrap();
    let night_from = |frames, model: &'static str| {
        let night = MadeUpSequence { frames, ..night() };
        night
            .write_with(photos.path(), FileType::Jpeg, |frame, details| {
                details.name = format!("{} {model}", frame + 1);
                details.model = Some(model);
            })
            .unwrap()
    };
    night_from(4, "Small");
    let files = night_from(6, "Large");

    let (report, _) = stack(photos.path());

    assert_eq!(report["frames_used"], names(&files));
    assert_eq!(report["frames_left_out"].as_array().unwrap().len(), 4);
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

/// Some programs lose what a photo says about its camera.
#[test]
fn a_photo_that_does_not_name_its_camera_belongs_to_the_only_one() {
    let order = assert_in_order(&night(), FileType::Jpeg, |frame, details| {
        counted(frame, details);
        details.name = shuffled(frame);
        match frame {
            3 => details.serial_number = None,
            8 => (details.maker, details.model, details.serial_number) = (None, None, None),
            _ => {}
        }
    });
    assert_eq!(order["sure"], true);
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
    assert!(said.contains("don't say when they were taken"), "{said}");
    let said = doubt(FileType::Jpeg, |_, details| {
        details.exposure_seconds = Some(40.0);
    });
    assert!(said.contains("before the one before them ended"), "{said}");
    let said = doubt(FileType::Raw, |frame, details| {
        details.shutter_count = Some(100 + frame * 7 % 12);
    });
    assert!(said.contains("contradict"), "{said}");
}
