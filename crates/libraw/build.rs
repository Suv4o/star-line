//! Compiles LibRaw without its own processing: no demosaicing, no colour, no writing of files.
//! LibRaw ships empty stand-ins (`*_ph.cpp`) for exactly this.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const UNPACKING: [&str; 7] = [
    "decoders",
    "decompressors",
    "integration",
    "metadata",
    "tables",
    "utils",
    "x3f",
];

fn main() {
    println!("cargo::rerun-if-changed=LibRaw");
    println!("cargo::rerun-if-changed=src/shim.cpp");

    let mut files: Vec<PathBuf> = UNPACKING
        .iter()
        .flat_map(|folder| fs::read_dir(format!("LibRaw/src/{folder}")).expect("LibRaw is here"))
        .map(|entry| entry.expect("LibRaw can be listed").path())
        .filter(|file| file.extension().is_some_and(|extension| extension == "cpp"))
        .collect();
    files.sort();
    let tiff = files
        .iter_mut()
        .find(|file| file.ends_with("metadata/tiff.cpp"))
        .expect("LibRaw reads TIFF files");
    *tiff = with_empty_tables(tiff);
    files.extend(
        [
            "LibRaw/src/libraw_datastream.cpp",
            "LibRaw/src/postprocessing/postprocessing_ph.cpp",
            "LibRaw/src/preprocessing/preprocessing_ph.cpp",
            "LibRaw/src/write/write_ph.cpp",
            "src/shim.cpp",
        ]
        .map(PathBuf::from),
    );

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++14")
        .include("LibRaw")
        .include("LibRaw/src/metadata") // for the copy that `with_empty_tables` writes elsewhere
        .define("LIBRAW_NODLL", None)
        .define("LIBRAW_CALLOC_RAWSTORE", None) // what can't be read stays 0
        .warnings(false)
        .files(files);
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc"); // LibRaw reports damaged files with C++ exceptions
    }
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        build.define("WIN32", None); // as LibRaw's own Windows build does
        println!("cargo::rustc-link-lib=ws2_32"); // for `ntohs`
    }
    build.compile("raw");
}

/// Writes a copy of this source file in which two tables start out as zeros, and returns its path.
///
/// LibRaw 0.22.3 looks up the colours of a RAW file in a table that it only fills in part. If a damaged file
/// names any other colour, it takes whatever was in memory there, and the same file is accepted one time and
/// refused the next.
fn with_empty_tables(tiff: &Path) -> PathBuf {
    let source = fs::read_to_string(tiff).expect("LibRaw's source can be read");
    let tables = "uchar cfa_pat[16], cfa_pc[] = {0, 1, 2, 3}, tab[256];";
    let times = source.matches(tables).count();
    assert_eq!(times, 1, "LibRaw has changed. Does it still need this?");
    let empty = "uchar cfa_pat[16] = {}, cfa_pc[] = {0, 1, 2, 3}, tab[256] = {};";
    // LibRaw's licence asks for a notice in changed files.
    let notice =
        "// Changed for Star Line on 2026-12-23: `cfa_pat` and `tab` start out as zeros.\n";
    let copy = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets it")).join("tiff.cpp");
    let changed = notice.to_owned() + &source.replace(tables, empty);
    fs::write(&copy, changed).expect("the build folder can be written to");
    copy
}
