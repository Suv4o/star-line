//! Star Line's window.

// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    star_line_app::builder()
        .run(star_line_app::context())
        .expect("the window can be opened");
}
