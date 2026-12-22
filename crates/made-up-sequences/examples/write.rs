//! Writes the default made-up night to a folder, to look at or to try the command on:
//!
//! ```bash
//! cargo run -p made-up-sequences --example write -- target/made-up-night
//! ```

use std::{env, fs, io};

use made_up_sequences::{FileType, MadeUpSequence};

fn main() -> io::Result<()> {
    let folder = env::args()
        .nth(1)
        .ok_or(io::Error::other("name a folder"))?;
    fs::create_dir_all(&folder)?;
    let files = MadeUpSequence::default().write(folder.as_ref(), FileType::Tiff16)?;
    println!("{} frames in {folder}", files.len());
    Ok(())
}
