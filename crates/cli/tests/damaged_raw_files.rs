//! Damages photos in thousands of ways, most of them RAW files. The command may stack such a file or refuse it
//! by name, but it may never crash.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use made_up_sequences::{Camera, FileType, MadeUpSequence, Mosaic};

const FILE: &str = "frame-0001.dng";

/// What was done to a file, and the file after that.
type Damaged = (String, Vec<u8>);

fn stack(photos: &Path, out: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_star-line"));
    command.arg("stack").arg(photos).arg("--out").arg(out);
    command
}

/// Makes macOS and Linux fill memory with a number before a program gets it, apart from its stack. If that
/// changes a result, it was read before anything was written there, and depends on chance.
const FILLED_MEMORY: [(&str, &str); 3] = [
    ("MallocPreScribble", "1"),
    ("MallocScribble", "1"),
    ("MALLOC_PERTURB_", "85"),
];

/// The size of a picture, and its file.
type Stacked = ((u32, u32), Vec<u8>);

/// Stacks one damaged file on the processor. Returns the picture, nothing if the file was refused by name,
/// or else what went wrong.
fn stack_alone(
    damaged: &[u8],
    folder: &Path,
    settings: &[(&str, &str)],
) -> Result<Option<Stacked>, String> {
    let (photos, out) = (folder.join("photos"), folder.join("out"));
    fs::create_dir_all(&photos).unwrap();
    fs::write(photos.join(FILE), damaged).unwrap();
    let output = stack(&photos, &out)
        .args(["--on", "processor"])
        .env("RAYON_NUM_THREADS", "1") // thousands of runs, and each has very little to do
        .envs(settings.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => {
            let picture = out.join("stack.tif");
            let size = image::image_dimensions(&picture).unwrap();
            Ok(Some((size, fs::read(&picture).unwrap())))
        }
        Some(1) if said.contains(FILE) => Ok(None),
        Some(1) => Err(format!("the file isn't named: {said}")),
        _ => Err(format!("{}: {said}", output.status)),
    }
}

/// Stacks damaged files together, on the graphics card if there is one. Returns what went wrong and with
/// which file, if anything did.
fn problem_together(damaged: &[Damaged]) -> Option<String> {
    let folder = tempfile::tempdir().unwrap();
    let (photos, out) = (folder.path().join("photos"), folder.path().join("out"));
    fs::create_dir(&photos).unwrap();
    for (number, (_, file)) in damaged.iter().enumerate() {
        fs::write(photos.join(format!("{number:04}.dng")), file).unwrap();
    }
    let output = stack(&photos, &out).output().unwrap();
    let problem = if output.status.success() {
        // The processor takes over from a card in trouble, so only the report tells.
        let report = fs::read(out.join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
        report["graphics_card_trouble"].as_str()?.to_owned()
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        format!("{}: {said}", output.status)
    };
    let (first, second) = damaged.split_at(damaged.len() / 2);
    let in_a_half = [first, second]
        .into_iter()
        .filter(|half| !half.is_empty() && half.len() < damaged.len())
        .find_map(problem_together);
    in_a_half.or_else(|| {
        let what = match damaged {
            [(what, _)] => what.clone(),
            _ => format!("{} files together, not one alone", damaged.len()),
        };
        Some(format!("{what}: {problem}"))
    })
}

/// A small RAW file with nothing wrong.
fn healthy(mosaic: Mosaic) -> Vec<u8> {
    let photos = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        width: 64,
        height: 48,
        frames: 1,
        camera: Camera {
            mosaic,
            ..Default::default()
        },
        ..Default::default()
    };
    night.write(photos.path(), FileType::Raw).unwrap();
    fs::read(photos.path().join(FILE)).unwrap()
}

/// Every byte before the values of the photosites is replaced: what the file says about its size, its
/// colours, its levels and where everything is.
#[test]
fn no_damage_to_the_details_of_a_raw_file_crashes_the_command() {
    let mut damages = Vec::new();
    for (mosaic, bytes_per_point) in [
        (Mosaic::Bayer, 2),
        (Mosaic::XTrans, 2),
        (Mosaic::AllColours, 6),
    ] {
        let healthy = healthy(mosaic);
        let details = healthy.len() - 64 * 48 * bytes_per_point;
        for at in 0..details {
            // Nothing, a little and a lot. 3 is also a fourth colour, where there are only three.
            for value in [0, 3, 255] {
                if healthy[at] != value {
                    let mut damaged = healthy.clone();
                    damaged[at] = value;
                    damages.push((format!("{mosaic:?}, byte {at} is {value}"), damaged));
                }
            }
        }
    }
    let tried = damages.len();
    assert!(tried > 3_000, "only {tried} damaged files");

    let stacked = Mutex::new(BTreeMap::<_, Vec<Damaged>>::new());
    let mut problems = for_each_at_once(damages, |folder, (what, damaged)| {
        let mut result = stack_alone(&damaged, folder, &[]);
        if cfg!(unix) && result != stack_alone(&damaged, folder, &FILLED_MEMORY) {
            result = Err("the result depends on chance".to_owned());
        }
        match result {
            Ok(None) => None,
            Ok(Some((size, _))) => {
                let mut stacked = stacked.lock().unwrap();
                stacked.entry(size).or_default().push((what, damaged));
                None
            }
            Err(problem) => Some(format!("{what}: {problem}")),
        }
    });

    // Starting the graphics card takes far longer than one of these files does, so it gets all of the same
    // size at once.
    let stacked = stacked.into_inner().unwrap();
    problems.extend(
        stacked
            .values()
            .filter_map(|same_size| problem_together(same_size)),
    );
    let some = &problems[..problems.len().min(5)];
    assert!(
        problems.is_empty(),
        "{} of {tried} damaged files, such as:\n{}",
        problems.len(),
        some.join("\n")
    );
}

/// LibRaw has no number for a colour like this, and used to take whatever was in memory instead.
#[test]
fn an_unknown_colour_in_a_raw_file_always_counts_as_red() {
    let folder = tempfile::tempdir().unwrap();
    let mut file = healthy(Mosaic::Bayer);
    let expected = stack_alone(&file, folder.path(), &[]).unwrap();
    assert!(expected.is_some(), "the healthy file was refused");

    let pattern = [0x8e, 0x82, 1, 0, 4, 0, 0, 0, 0, 1, 1, 2]; // CFAPattern: red, green, green, blue
    let at = file.windows(12).position(|entry| entry == pattern).unwrap();

    // Many, because what is in memory can also be right by chance.
    for unknown in (3..=255).step_by(12) {
        file[at + 8] = unknown;
        for settings in [&[][..], &FILLED_MEMORY] {
            let stacked = stack_alone(&file, folder.path(), settings).unwrap();
            assert!(stacked == expected, "colour {unknown} wasn't red");
        }
    }
}

/// Runs a test on many things, each thread with a folder of its own. Returns what went wrong.
fn for_each_at_once<T: Send>(
    things: Vec<T>,
    test: impl Fn(&Path, T) -> Option<String> + Sync,
) -> Vec<String> {
    let left = Mutex::new(things);
    let problems = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| {
                let folder = tempfile::tempdir().unwrap();
                loop {
                    let next = left.lock().unwrap().pop();
                    let Some(thing) = next else { break };
                    let problem = test(folder.path(), thing);
                    problems.lock().unwrap().extend(problem);
                }
            });
        }
    });
    problems.into_inner().unwrap()
}

/// Every byte in front of the picture is replaced: the time, the counters and where they are, too. The frames
/// before and after it are healthy, so whatever it says is compared with something.
#[test]
fn no_damage_to_times_and_counters_crashes_the_command() {
    let mut damages = Vec::new();
    for (file_type, converted) in [(FileType::Jpeg, false), (FileType::Raw, true)] {
        let photos = tempfile::tempdir().unwrap();
        let night = MadeUpSequence {
            width: 48,
            height: 32,
            frames: 3,
            ..Default::default()
        };
        let files = night
            .write_with(photos.path(), file_type, |frame, details| {
                details.shutter_count = Some(48_211 + frame);
                details.file_number = Some((101, 9998 + frame as u16));
                details.serial_number = Some("6054321");
                details.time_zone = Some("+01:00");
                details.converted = converted;
            })
            .unwrap();
        let healthy = files
            .iter()
            .map(|file| fs::read(file).unwrap())
            .collect::<Vec<_>>();
        let end = files[0].extension().unwrap().to_str().unwrap().to_owned();
        let start_of_picture = [0xFF, 0xDA];
        let before_picture = match file_type {
            FileType::Jpeg => healthy[1]
                .windows(2)
                .position(|part| part == start_of_picture),
            _ => Some(healthy[1].len() - 48 * 32 * 2),
        };
        for at in 0..before_picture.unwrap() {
            for value in [0, 3, 255] {
                if healthy[1][at] != value {
                    let mut files = healthy.clone();
                    files[1][at] = value;
                    damages.push((end.clone(), format!("byte {at} is {value}"), files));
                }
            }
        }
    }
    let tried = damages.len();
    assert!(tried > 4_000, "only {tried} damaged files");

    let problems = for_each_at_once(damages, |folder, (end, what, files)| {
        let (photos, out) = (folder.join("photos"), folder.join("out"));
        fs::create_dir_all(&photos).unwrap();
        for (number, file) in files.iter().enumerate() {
            fs::write(photos.join(format!("{number}.{end}")), file).unwrap();
        }
        let output = stack(&photos, &out)
            .args(["--on", "processor"])
            .env("RAYON_NUM_THREADS", "1")
            .output()
            .unwrap();
        fs::remove_dir_all(&photos).unwrap();
        // It may be used, left out or refused.
        let is_fine = matches!(output.status.code(), Some(0 | 1));
        (!is_fine).then(|| format!("{end}, {what}: {}", String::from_utf8_lossy(&output.stderr)))
    });
    assert!(
        problems.is_empty(),
        "{} of {tried}: {:?}",
        problems.len(),
        &problems[..problems.len().min(5)]
    );
}
