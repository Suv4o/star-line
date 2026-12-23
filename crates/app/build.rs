use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=page/dist");
    if !Path::new("page/dist/index.html").exists() {
        println!(
            "cargo::error=The window's page isn't built yet. In crates/app/page, run `npm ci` and `npm run build`."
        );
        return;
    }
    tauri_build::build();
}
