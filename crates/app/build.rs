use std::fs;
use std::path::Path;
use std::time::SystemTime;

/// What the page is built from.
const SOURCES: [&str; 7] = [
    "page/src",
    "page/index.html",
    "page/vite.config.ts",
    "page/tsconfig.json",
    "page/package.json",
    "page/package-lock.json",
    "../../design-system/tokens.css",
];

fn main() {
    println!("cargo::rerun-if-changed=page/dist");
    for source in SOURCES {
        println!("cargo::rerun-if-changed={source}");
    }
    let Ok(built) = fs::metadata("page/dist/index.html").and_then(|page| page.modified()) else {
        println!(
            "cargo::error=The window's page isn't built yet. In crates/app/page, run `npm ci` and `npm run build`."
        );
        return;
    };
    // The window would show the old page, and its tests would pass or fail for the wrong reason. This goes by the dates
    // of the files, so a copy that keeps an older date gets through.
    let newer = SOURCES
        .iter()
        .find(|source| last_change(Path::new(source)).is_none_or(|changed| changed > built));
    if let Some(source) = newer {
        println!(
            "cargo::error=The window's page is older than {source}. In crates/app/page, run `npm ci` and `npm run build`."
        );
        return;
    }
    tauri_build::build();
}

/// When a file, or anything in a folder, was changed last. A folder itself changes when a file in it is deleted.
fn last_change(path: &Path) -> Option<SystemTime> {
    let itself = fs::metadata(path).and_then(|about| about.modified()).ok();
    let inside = fs::read_dir(path).into_iter().flatten().flatten();
    let inside = inside.filter_map(|entry| last_change(&entry.path()));
    inside.chain(itself).max()
}
