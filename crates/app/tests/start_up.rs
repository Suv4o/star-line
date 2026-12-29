//! Starts the real app, drops folders on its window and looks at what the window shows. This checks that
//! the engine, the window and the page inside it are connected. `page/tests` checks the page in detail.

use std::env;
use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, RgbaImage};
use made_up_sequences::{FileType, Foreground, MadeUpSequence};
use serde_json::{Value, json};
use star_line_engine::Project;
use tauri::{EventTarget, LogicalSize, Manager, WebviewWindow};

/// Far longer than anything here takes, even on a slow computer without a graphics card.
const PATIENCE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    if !has_screen() {
        assert!(
            env::var_os("STAR_LINE_NEEDS_WINDOW").is_none(),
            "there is no screen to open the window on"
        );
        println!("skipped: the window, because there is no screen to open it on");
        return ExitCode::SUCCESS;
    }
    the_app_opens_and_stays_open();
    let app = star_line_app::builder()
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .expect("the app has a window");
            thread::spawn(move || {
                let checks = panic::catch_unwind(AssertUnwindSafe(|| check(&window)));
                window.app_handle().exit(checks.is_err().into());
            });
            Ok(())
        })
        .build(star_line_app::context())
        .expect("the app can start");
    match app.run_return(|_, _| {}) {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Only Linux computers are commonly used without a screen.
fn has_screen() -> bool {
    !cfg!(target_os = "linux")
        || ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|screen| env::var_os(screen).is_some_and(|name| !name.is_empty()))
}

/// The checks below start the app's parts themselves. This one starts what a user starts.
fn the_app_opens_and_stays_open() {
    let mut app = Command::new(env!("CARGO_BIN_EXE_star-line-app"))
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_secs(2));
    let ended = app.try_wait().unwrap();
    app.kill().ok();
    app.wait().unwrap();
    assert!(
        ended.is_none(),
        "the app closed by itself: {}",
        ended.unwrap()
    );
}

fn check(window: &WebviewWindow) {
    // The drops below only pretend, so this makes sure that real ones get to the page too.
    assert!(window.config().app.windows[0].drag_drop_enabled);
    let threads = thread::available_parallelism().unwrap().get();
    assert!(
        threads <= 2 || rayon::current_num_threads() <= threads - 2,
        "the engine leaves no threads free for the window"
    );

    let home = tempfile::tempdir().unwrap();
    // Small enough for the pictures below to be larger than it, also on screens with fine pixels.
    window.set_size(LogicalSize::new(900, 700)).unwrap();
    wait_for(window, "button('Choose a folder…')");
    wait_for(
        window,
        "[...document.fonts].some(font => font.family.includes('Ubuntu Sans') && font.status === 'loaded')",
    );

    a_folder_without_photos_is_explained(window, &home.path().join("empty"));
    a_night_is_shown_exactly_as_the_engine_stacks_it(window, &home.path().join("night"));
    fine_details_keep_their_brightness_from_further_away(window, &home.path().join("rows"));
    a_frame_can_be_left_out_and_brought_back(window, &home.path().join("another night"));
}

fn a_folder_without_photos_is_explained(window: &WebviewWindow, folder: &Path) {
    fs::create_dir(folder).unwrap();
    drop_on(window, folder);
    wait_for(
        window,
        "text().includes('There are no RAW, TIFF or JPEG photos in')",
    );
}

fn a_night_is_shown_exactly_as_the_engine_stacks_it(window: &WebviewWindow, folder: &Path) {
    fs::create_dir(folder).unwrap();
    let night = MadeUpSequence {
        width: 4000,
        height: 2700,
        // The trails around it cross the edges of four tiles.
        pole: (520.0, 500.0),
        foreground: Some(Foreground {
            top: 2300,
            light: [0.05, 0.03, 0.02],
            rocks: 0.0,
        }),
        frames: 3,
        ..Default::default()
    };
    night.write(folder, FileType::Tiff16).unwrap();
    // What the window has to show: the file that the engine writes for the same project.
    let (stack, _) = star_line_engine::stack(&Project::new(folder), None, |_| {}).unwrap();
    let file = folder.with_extension("tif");
    stack.write_tiff(&file).unwrap();
    let stack = image::open(file).unwrap().into_rgb16();
    let on_screen = |x: u32, y: u32| {
        let steps = stack.get_pixel(x, y).0;
        steps.map(|value| (f64::from(value) / 65_535.0 * 255.0).round() as u8)
    };

    // Everything that the page says while it waits, also what is gone again after a moment.
    let note_steps = "window.steps = [];
        const note = change => window.steps.push(...[...change.addedNodes].map(text => text.data));
        const observer = new MutationObserver(changes => changes.forEach(note));
        observer.observe(document.querySelector('#work p'), { childList: true });";
    run(window, note_steps);
    drop_on(window, folder);
    wait_for(window, "button('100%') && text().includes('3 frames')");
    wait_for(window, "window.steps.at(-1) === 'Finishing the picture'");
    let mut steps: Vec<String> = serde_json::from_value(ask(window, "window.steps")).unwrap();
    steps.dedup();
    let expected = [
        "Getting ready",
        "1 of 3 frames looked at",
        "2 of 3 frames looked at",
        "3 of 3 frames looked at",
        "0 of 3 frames stacked",
        "1 of 3 frames stacked",
        "2 of 3 frames stacked",
        "Finishing the picture",
    ];
    assert_eq!(steps, expected);

    let drawn_with = ask(window, "canvas().dataset.drawnWith");
    let card = ask(
        window,
        "(() => {
            const gl = document.createElement('canvas').getContext('webgl2');
            const names = gl?.getExtension('WEBGL_debug_renderer_info');
            return gl && gl.getParameter(names ? names.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
        })()",
    );
    println!("the window draws with: {drawn_with}, and the graphics card is called: {card}");
    // Every Mac that the app runs on has a graphics card.
    assert!(!cfg!(target_os = "macos") || drawn_with == "webgl");

    click(window, "100%");
    let corner = look(window, (-1e6, -1e6));
    assert_shows(&corner, on_screen);
    let corner = look(window, (1e6, 1e6));
    let (left, top) = (4000 - corner.width(), 2700 - corner.height());
    assert_shows(&corner, |x, y| on_screen(left + x, top + y));

    click(window, "Whole picture");
    let whole = look(window, (0.0, 0.0));
    let (width, height) = (f64::from(whole.width()), f64::from(whole.height()));
    let zoom = (width / 4000.0).min(height / 2700.0);
    assert!(zoom < 0.5, "a smaller copy isn't needed at {zoom}");
    let at = |x: f64, y: f64| {
        let x = (width - 4000.0 * zoom) / 2.0 + x * zoom;
        let y = (height - 2700.0 * zoom) / 2.0 + y * zoom;
        whole.get_pixel(x as u32, y as u32).0
    };
    // Worked out by hand from the light of the sky and of the foreground, with the sRGB curve.
    let (sky, foreground) = ([25, 29, 39], [63, 48, 39]);
    assert_alike(at(3000.0, 60.0), sky, "the sky at the top");
    assert_alike(at(3960.0, 2200.0), sky, "the sky at the right edge");
    assert_alike(
        at(40.0, 2400.0),
        foreground,
        "the foreground at the left edge",
    );
    assert_alike(
        at(3960.0, 2660.0),
        foreground,
        "the foreground in the corner",
    );
    let around = whole.get_pixel(whole.width() / 2, 1).0;
    let beside = whole.get_pixel(1, whole.height() / 2).0;
    assert!(
        around == [31; 3] || beside == [31; 3],
        "around the picture there is {around:?} and {beside:?} instead of the surround"
    );
}

/// Half of the light is there, so from further away it has to look half as bright: 188 on the sRGB curve.
/// Averaging the values of the curve instead of light would give 128.
fn fine_details_keep_their_brightness_from_further_away(window: &WebviewWindow, folder: &Path) {
    fs::create_dir(folder).unwrap();
    let rows = |_, y| Rgb([if y % 2 == 0 { u16::MAX } else { 0 }; 3]);
    let photo = ImageBuffer::from_fn(4000, 2700, rows);
    photo.save(folder.join("1.tif")).unwrap();

    drop_on(window, folder);
    // While it works, the page says how many frames are done and still has the picture before.
    let is_done = "document.querySelector('#work').hidden && text().includes('1 frame')";
    wait_for(window, is_done);
    let [first, second] = [1, 2].map(|picture| length_of_first_tile(window, picture));
    assert_eq!(first, Value::Null, "the picture before is still handed out");
    assert_eq!(second, 512 * 512 * 4);

    let whole = look(window, (0.0, 0.0));
    let middle = whole.get_pixel(whole.width() / 2, whole.height() / 2).0;
    assert_alike(middle, [188; 3], "rows of black and white");
}

/// The page tells the engine what the user decided. If a choice got lost on the way, the page would still offer to stack
/// again.
fn a_frame_can_be_left_out_and_brought_back(window: &WebviewWindow, folder: &Path) {
    fs::create_dir(folder).unwrap();
    let night = MadeUpSequence {
        frames: 3,
        ..Default::default()
    };
    let files = night.write(folder, FileType::Tiff16).unwrap();
    fs::copy(&files[2], folder.join("the same again.tif")).unwrap();
    let is_stacked = |frames: &str, state: &str| {
        format!(
            "document.querySelector('.notes').innerText === '{frames}'
                && text().includes('{state}') && !button('Stack again')"
        )
    };
    drop_on(window, folder);
    wait_for(window, &is_stacked("3 of 4 frames", "Used"));

    let to_the_last = "document.querySelector('[role=listbox]')
        .dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));";
    run(window, to_the_last);
    wait_for(window, "text().includes('Left out: shows the same as')");
    click(window, "Use this frame");
    wait_for(window, "button('Stack again')");
    click(window, "Stack again");
    wait_for(window, &is_stacked("3 of 4 frames", "Brought back by you"));

    click(window, "Leave out");
    wait_for(window, "button('Stack again')");
    click(window, "Stack again");
    wait_for(window, &is_stacked("2 of 4 frames", "Left out: "));
}

/// How many bytes the tile at the top left has. Null if the engine doesn't hand it out.
fn length_of_first_tile(window: &WebviewWindow, picture: u32) -> Value {
    let fetch = format!(
        "window.fetched = undefined;
        const tiles = window.__TAURI_INTERNALS__.convertFileSrc('', 'tile');
        fetch(tiles + '{picture}/0/0/0')
            .then(async answer => {{ window.fetched = {{ length: answer.ok ? (await answer.arrayBuffer()).byteLength : null }}; }});"
    );
    run(window, &fetch);
    wait_for(window, "window.fetched")["length"].clone()
}

/// Checks every point of what the window shows. One step of 255 may be lost on the way to the screen.
#[track_caller]
fn assert_shows(window: &RgbImage, expected: impl Fn(u32, u32) -> [u8; 3]) {
    for (x, y, shown) in window.enumerate_pixels() {
        assert_alike(shown.0, expected(x, y), &format!("the window at {x}, {y}"));
    }
}

#[track_caller]
fn assert_alike(shown: [u8; 3], expected: [u8; 3], what: &str) {
    let alike = shown.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(alike, "{what} is {shown:?} instead of {expected:?}");
}

/// Tells the page that a folder was dropped, in the way Tauri does.
fn drop_on(window: &WebviewWindow, folder: &Path) {
    use tauri::Emitter;
    let payload = json!({ "paths": [folder], "position": { "x": 100, "y": 100 } });
    let page = EventTarget::webview("main");
    window.emit_to(page, "tauri://drag-drop", payload).unwrap();
}

fn click(window: &WebviewWindow, name: &str) {
    run(window, &format!("button('{name}').click();"));
}

/// Scrolls the picture and returns what the window then shows, once everything is sharp.
fn look(window: &WebviewWindow, (right, down): (f64, f64)) -> RgbImage {
    // The canvas can only be read right after it was drawn. A scroll makes the page draw, and what is asked
    // for after that comes later in the same frame.
    let scroll_and_read = format!(
        "window.looked = undefined;
        canvas().dispatchEvent(new WheelEvent('wheel', {{ deltaX: {right}, deltaY: {down}, bubbles: true, cancelable: true }}));
        requestAnimationFrame(() => {{
            const {{ width, height }} = canvas();
            const copy = new OffscreenCanvas(width, height).getContext('2d');
            copy.drawImage(canvas(), 0, 0);
            const {{ data }} = copy.getImageData(0, 0, width, height);
            const points = [];
            for (let at = 0; at < data.length; at += 4096) points.push(String.fromCharCode(...data.subarray(at, at + 4096)));
            window.looked = {{ width, height, points: btoa(points.join('')), sharp: canvas().dataset.sharp }};
        }});"
    );
    run(window, &scroll_and_read);
    // The first drawing asks for the tiles. Before it, the page still says what was true for the last one.
    wait_for(window, "window.looked && canvas().dataset.sharp === 'true'");
    run(window, &scroll_and_read);
    let looked = wait_for(window, "window.looked");
    let size = |name: &str| looked[name].as_u64().unwrap() as u32;
    let points = from_base64(looked["points"].as_str().unwrap());
    assert_eq!(looked["sharp"], "true");
    let picture = RgbaImage::from_raw(size("width"), size("height"), points).unwrap();
    DynamicImage::from(picture).into_rgb8()
}

fn from_base64(text: &str) -> Vec<u8> {
    let value = |letter: u8| match letter {
        b'A'..=b'Z' => letter - b'A',
        b'a'..=b'z' => letter - b'a' + 26,
        b'0'..=b'9' => letter - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 0,
    };
    let bytes = text
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|letters| {
            let bits = letters
                .iter()
                .fold(0, |bits, &letter| bits << 6 | u32::from(value(letter)));
            let [_, bytes @ ..] = bits.to_be_bytes();
            bytes
        });
    let padding = text.bytes().rev().take_while(|&letter| letter == b'=');
    let length = text.len() / 4 * 3 - padding.count();
    bytes.take(length).collect()
}

/// Waits until something in the page is there, and returns it.
#[track_caller]
fn wait_for(window: &WebviewWindow, wanted: &str) -> Value {
    let started = Instant::now();
    loop {
        let found = ask(window, wanted);
        if !matches!(found, Value::Null | Value::Bool(false)) {
            return found;
        }
        if started.elapsed() > PATIENCE {
            // The system doesn't draw a window that can't be seen.
            let hidden = ask(window, "document.visibilityState === 'hidden'") == true;
            let hint = if hidden {
                "\nIt can't be seen. Is the screen locked, or is another window in front?"
            } else {
                ""
            };
            let says = ask(window, "text()");
            panic!("the window never got to: {wanted}\nIt says: {says}{hint}");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Runs JavaScript in the page.
#[track_caller]
fn run(window: &WebviewWindow, script: &str) {
    ask(window, &format!("(() => {{ {script} }})()"));
}

/// Returns the value of a JavaScript expression in the page.
#[track_caller]
fn ask(window: &WebviewWindow, expression: &str) -> Value {
    let script = format!(
        "(() => {{
            const text = () => document.body.innerText;
            const canvas = () => document.querySelector('canvas');
            const button = name => [...document.querySelectorAll('button')]
                .find(button => button.innerText.trim() === name && button.checkVisibility());
            try {{
                const value = {expression};
                return value instanceof Element ? true : value ?? null;
            }} catch (reason) {{
                return {{ trouble: String(reason) }};
            }}
        }})()"
    );
    let (answer, answers) = mpsc::channel();
    let send = move |value| {
        answer.send(value).ok();
    };
    window.eval_with_callback(script, send).unwrap();
    let value = match answers.recv_timeout(PATIENCE) {
        Ok(value) => value,
        // The window has only just opened, and there is no page in it yet.
        Err(RecvTimeoutError::Disconnected) => return Value::Null,
        Err(RecvTimeoutError::Timeout) => panic!("the page doesn't answer: {expression}"),
    };
    let value = serde_json::from_str(&value).unwrap_or(Value::Null);
    if let Some(trouble) = value.get("trouble") {
        panic!("{trouble} in: {expression}");
    }
    value
}
