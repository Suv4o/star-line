//! Finds duplicates: photos that show the same frame, because a file is there twice or was turned into a DNG.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::details::Details;
use crate::names::pattern;
use crate::photo::has_type;

/// For each photo that shows the same frame as another, the place of the one to use. The photos are sorted
/// by name.
pub(crate) fn find(photos: &[PathBuf], details: &[Details]) -> HashMap<usize, usize> {
    let all = || vec![(0..photos.len()).collect::<Vec<_>>()];
    // A camera takes only one photo with the same time and the same shutter count.
    let same_moment = split(all(), |place| {
        let photo = &details[place];
        Some((photo.time?, photo.shutter_count?, &photo.camera))
    });
    // Without a shutter count, only a file with the same content is a duplicate. Look at as few files as
    // possible as a whole, because a night of large TIFF files takes minutes to read.
    let same_size = split(all(), |place| {
        let size = photos[place].metadata().ok()?.len();
        Some((size, details[place].time))
    });
    let same_parts = split(same_size, |place| some_parts(&photos[place]).ok());
    let same_content = split(same_parts, |place| fingerprint(&photos[place]).ok());

    // "photo 3 copy" goes less well with the other names than "photo 3".
    let mut patterns = HashMap::<_, usize>::new();
    for photo in photos {
        *patterns.entry(pattern(photo)).or_default() += 1;
    }

    let mut duplicates = HashMap::new();
    // The same moment counts last: photos with the same content can all be converted from another one.
    for same in same_content.into_iter().chain(same_moment) {
        let to_use = same.iter().min_by_key(|&&place| {
            let file = &photos[place];
            // Camera files come before converted ones, and whole files before those that are cut off.
            let is_second_choice = has_type(file, &["dng", "jpg", "jpeg"]);
            let size = file.metadata().map_or(0, |about| about.len());
            let alike = patterns[&pattern(file)];
            (
                is_second_choice,
                Reverse(size),
                Reverse(alike),
                file.as_os_str().len(),
                place,
            )
        });
        let to_use = *to_use.expect("no group is empty");
        let others = same.into_iter().filter(|&place| place != to_use);
        duplicates.extend(others.map(|place| (place, to_use)));
    }
    duplicates
}

/// Splits groups of photos into smaller ones that also have this in common. Those that are alone then are
/// left out, and so are those without a key.
fn split<K: Eq + Hash + Send>(
    groups: Vec<Vec<usize>>,
    key: impl Fn(usize) -> Option<K> + Sync,
) -> Vec<Vec<usize>> {
    let split_one = |group: Vec<usize>| {
        let keys: Vec<_> = group.par_iter().map(|&place| key(place)).collect();
        let mut smaller = HashMap::<_, Vec<_>>::new();
        for (place, key) in group.into_iter().zip(keys) {
            if let Some(key) = key {
                smaller.entry(key).or_default().push(place);
            }
        }
        smaller.into_values().filter(|group| group.len() > 1)
    };
    groups.into_iter().flat_map(split_one).collect()
}

/// Pieces from all over a file, which are enough to tell most photos apart.
fn some_parts(file: &Path) -> io::Result<Vec<u8>> {
    const PARTS: u64 = 16;
    const LENGTH: u64 = 1024;
    let mut file = File::open(file)?;
    let size = file.metadata()?.len();
    let mut parts = Vec::new();
    for part in 0..PARTS {
        file.seek(SeekFrom::Start(size / PARTS * part))?;
        Read::by_ref(&mut file)
            .take(LENGTH)
            .read_to_end(&mut parts)?;
    }
    Ok(parts)
}

/// A number made from everything in a file. No two photos have the same one by chance.
fn fingerprint(file: &Path) -> io::Result<u64> {
    let mut file = File::open(file)?;
    let mut hasher = DefaultHasher::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        match file.read(&mut piece)? {
            0 => return Ok(hasher.finish()),
            length => hasher.write(&piece[..length]),
        }
    }
}
