//! Compiles LibRaw without its own processing: no demosaicing, no colour, no writing of files.
//! LibRaw ships empty stand-ins (`*_ph.cpp`) for exactly this.

use std::env;
use std::fs;
use std::path::PathBuf;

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
