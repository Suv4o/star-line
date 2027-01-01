//! What the tests can stack on.

use std::env;
use std::process::Command;

use image::{ImageBuffer, Rgb};

use crate::command;

/// Whether there is a graphics card to test, a slow stand-in made of software included. CI sets
/// `STAR_LINE_NEEDS_GRAPHICS_CARD`, so that there these tests can't be skipped without anyone noticing.
pub fn has_graphics_card() -> bool {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let point = ImageBuffer::<Rgb<u16>, _>::from_raw(1, 1, vec![1, 2, 3]).unwrap();
    point.save(photos.path().join("1.tif")).unwrap();
    let mut command = Command::new(command::path());
    command.args(["stack", "--on", "graphics-card"]);
    let command = command.arg(photos.path()).arg("--out").arg(out.path());
    let output = command.output().unwrap();
    if output.status.success() {
        return true;
    }
    let message = String::from_utf8_lossy(&output.stderr);
    // Any other trouble is a mistake of ours, and skipping would hide it.
    let is_missing = message.contains("none was found") || message.contains("too old or too small");
    assert!(is_missing, "{message}");
    assert!(
        env::var_os("STAR_LINE_NEEDS_GRAPHICS_CARD").is_none(),
        "{message}"
    );
    println!("skipped: {message}");
    false
}
