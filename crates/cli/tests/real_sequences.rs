//! Stacks real sequences, read in place from the folder in `STAR_LINE_TEST_DATA`: one folder per
//! sequence. Without it, these tests have nothing to do and pass.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::{ImageBuffer, Rgb};

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

/// The sequences with TIFF or JPEG frames, each with its frames in order.
fn sequences() -> Vec<(PathBuf, Vec<PathBuf>)> {
    let parent = env::var_os("STAR_LINE_TEST_DATA").filter(|parent| !parent.is_empty());
    let Some(parent) = parent else {
        println!("skipped: STAR_LINE_TEST_DATA isn't set");
        return Vec::new();
    };
    let found: Vec<_> = files(Path::new(&parent))
        .into_iter()
        .filter(|folder| folder.is_dir())
        .map(|folder| {
            let mut frames = files(&folder);
            frames.retain(|file| is_photo(file));
            (folder, frames)
        })
        .filter(|(_, frames)| !frames.is_empty())
        .collect();
    if found.is_empty() {
        println!("skipped: no TIFF or JPEG sequences in {}", parent.display());
    }
    found
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

fn is_photo(file: &Path) -> bool {
    let name = file.file_name().unwrap().to_string_lossy().to_lowercase();
    let known = [".tif", ".tiff", ".jpg", ".jpeg"];
    !name.starts_with('.') && known.iter().any(|end| name.ends_with(end))
}

fn open(file: &Path) -> Picture {
    image::open(file).unwrap().into_rgb16()
}

#[test]
fn no_light_is_lost_from_real_sequences() {
    for (folder, frames) in sequences() {
        let out = tempfile::tempdir().unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_star-line"))
            .args([
                "stack".as_ref(),
                folder.as_path(),
                "--out".as_ref(),
                out.path(),
            ])
            .output()
            .unwrap();
        let name = folder.display();
        assert!(
            run.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&run.stderr)
        );

        let report = fs::read_to_string(out.path().join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let used = report["frames_used"].as_array().unwrap().len();
        assert_eq!(used, frames.len(), "{name}: frames used");
        println!("{name}: {used} frames in {} s", report["stacking_seconds"]);

        // The first, middle and last frame: nowhere brighter than the stack in all three colours.
        let stack = open(&out.path().join("stack.tif"));
        for frame in [0, frames.len() / 2, frames.len() - 1] {
            let frame = &frames[frame];
            let photo = open(frame);
            assert_eq!(photo.dimensions(), stack.dimensions(), "{name}: size");
            let lost = photo
                .pixels()
                .zip(stack.pixels())
                .filter(|(photo, stack)| (0..3).all(|channel| photo[channel] > stack[channel]))
                .count();
            assert_eq!(
                lost,
                0,
                "{}: points missing from the stack",
                frame.display()
            );
        }
    }
}
