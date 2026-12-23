//! What can be learned from the names of files.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The name of a file, as messages and the report give it.
pub(crate) fn file_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Sorts files by name the way people do: "photo 9" comes before "photo 10".
pub(crate) fn by_name(file: &Path) -> impl Ord + use<> {
    let part = |name: Option<&OsStr>| {
        name.map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    // Names that only differ in small and capital letters or in zeros still need an order.
    let exactly: Option<OsString> = file.file_name().map(Into::into);
    (
        words_and_numbers(&part(file.file_stem())),
        part(file.extension()),
        exactly,
    )
}

/// The words in a file's name, without the numbers. Photos that were named together have the same.
pub(crate) fn pattern(file: &Path) -> Vec<String> {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let pairs = words_and_numbers(&name).into_iter();
    pairs.map(|(word, ..)| word).collect()
}

/// Pairs of a word and the number after it. Of two numbers without zeros in front, the longer is larger.
fn words_and_numbers(mut name: &str) -> Vec<(String, usize, String)> {
    let mut pairs = Vec::new();
    while !name.is_empty() {
        let (word, rest) = split_at(name, |letter| letter.is_ascii_digit());
        let (number, rest) = split_at(rest, |letter| !letter.is_ascii_digit());
        let number = number.trim_start_matches('0');
        pairs.push((word.to_owned(), number.len(), number.to_owned()));
        name = rest;
    }
    pairs
}

fn split_at(text: &str, is_end: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(is_end).unwrap_or(text.len()))
}

/// The camera's numbers in the names of files, if all of them look like a camera's: four letters that are the
/// same everywhere, such as "_DSC", then four digits. A program may have added the same ending to all of them.
pub(crate) fn numbers_in_names(files: &[PathBuf]) -> impl Iterator<Item = Option<u16>> {
    let first = files.first().and_then(|file| parts_of_name(file));
    files.iter().map(move |file| {
        let (letters, number, ending) = parts_of_name(file)?;
        let (same_letters, _, same_ending) = first?;
        (letters == same_letters && ending == same_ending).then(|| number.parse().ok())?
    })
}

fn parts_of_name(file: &Path) -> Option<(&str, &str, &str)> {
    let name = file.file_stem()?.to_str()?;
    let (letters, rest) = name.split_at_checked(4)?;
    let (number, ending) = rest.split_at_checked(4)?;
    let is_number = number.bytes().all(|digit| digit.is_ascii_digit());
    let goes_on = ending.starts_with(|letter: char| letter.is_ascii_digit());
    (is_number && !goes_on).then_some((letters, number, ending))
}
