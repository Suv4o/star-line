//! Damages RAW files in thousands of ways. The command may stack such a file or refuse it by name, but
//! it may never crash.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use made_up_sequences::{Camera, FileType, MadeUpSequence, Mosaic};

const FILE: &str = "frame-0001.dng";

/// What went wrong with one damaged file, if anything did.
fn problem_with(damaged: &[u8], on: &[&str], folder: &Path) -> Option<String> {
    let photos = folder.join("photos");
    fs::create_dir_all(&photos).unwrap();
    fs::write(photos.join(FILE), damaged).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_star-line"))
        .args(["stack".as_ref(), &*photos, "--out".as_ref()])
        .arg(folder.join("out"))
        .args(on)
        .env("RAYON_NUM_THREADS", "1") // thousands of runs, and each has very little to do
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => None,
        Some(1) if said.contains(FILE) => None,
        Some(1) => Some(format!("the file isn't named: {said}")),
        _ => Some(format!("{}: {said}", output.status)),
    }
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
        let healthy = fs::read(photos.path().join(FILE)).unwrap();
        let details = healthy.len() - 64 * 48 * bytes_per_point;
        for at in 0..details {
            // Nothing, a little and a lot. 3 is also a fourth colour, where there are only three.
            for value in [0, 3, 255] {
                if healthy[at] != value {
                    let mut damaged = healthy.clone();
                    damaged[at] = value;
                    let what = format!("{mosaic:?}, byte {at} is {value}");
                    if value == 255 {
                        // Starting the graphics card takes longer than all the rest, so it gets only
                        // these.
                        damages.push((what.clone(), &[][..], damaged.clone()));
                    }
                    damages.push((what, &["--on", "processor"], damaged));
                }
            }
        }
    }
    let tried = damages.len();
    assert!(tried > 3_000, "only {tried} damaged files");

    let left = Mutex::new(damages);
    let problems = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| {
                let folder = tempfile::tempdir().unwrap();
                loop {
                    let next = left.lock().unwrap().pop();
                    let Some((what, on, damaged)) = next else {
                        break;
                    };
                    if let Some(problem) = problem_with(&damaged, on, folder.path()) {
                        problems
                            .lock()
                            .unwrap()
                            .push(format!("{what} {on:?}: {problem}"));
                    }
                }
            });
        }
    });

    let problems = problems.into_inner().unwrap();
    let some = &problems[..problems.len().min(5)];
    assert!(
        problems.is_empty(),
        "{} of {tried} damaged files, such as:\n{}",
        problems.len(),
        some.join("\n")
    );
}
