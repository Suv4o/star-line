//! Writes a made-up night to a folder, to look at or to try the command on. By default it is a clear and quiet one:
//!
//! ```bash
//! cargo run --release -p made-up-sequences --example write -- target/made-up-night
//! ```
//!
//! With a list of times and settings, it is that night. This one has everything that the time line marks:
//!
//! ```bash
//! cargo run --release -p made-up-sequences --example write -- target/eventful-night \
//!   crates/made-up-sequences/nights/eventful.csv
//! ```
//!
//! `ListedNight` in `src/listed.rs` says what can be in a list. With `small` at the end, the pictures are tiny and have
//! a single star in them. That is enough to try which photos the engine leaves out, and hundreds take a second.

use std::path::Path;
use std::{env, fs, io};

use made_up_sequences::{FileType, ListedNight, MadeUpSequence};

fn main() -> io::Result<()> {
    let options: Vec<_> = env::args().skip(1).collect();
    let options: Vec<_> = options.iter().map(String::as_str).collect();
    let (folder, list, look) = match options[..] {
        [folder] => (folder, None, MadeUpSequence::default()),
        [folder, list] => (folder, Some(list), MadeUpSequence::of_few_stars()),
        [folder, list, "small"] => (folder, Some(list), MadeUpSequence::of_one_star()),
        _ => {
            return Err(io::Error::other(
                "name a folder, and maybe a list and `small`",
            ));
        }
    };
    let folder = Path::new(folder);
    let is_empty = fs::read_dir(folder).map_or(true, |mut files| files.next().is_none());
    if !is_empty {
        let trouble = format!("{} isn't empty, so name a new folder", folder.display());
        return Err(io::Error::other(trouble));
    }
    let files = match list {
        None => {
            fs::create_dir_all(folder)?;
            look.write(folder, FileType::Tiff16)?
        }
        Some(list) => {
            let night = fs::read_to_string(list).map_err(|trouble| trouble.to_string());
            let night = night.and_then(|night| ListedNight::read(&night));
            let night = night.map_err(|trouble| io::Error::other(format!("{list}: {trouble}")))?;
            fs::create_dir_all(folder)?;
            night.write(folder, look, FileType::Tiff16)?
        }
    };
    println!("{} frames in {}", files.len(), folder.display());
    Ok(())
}
