//! Star Line's window: a thin layer over the engine. The page in `page/` is all the user sees. It asks for
//! photos to be stacked, and fetches the picture in tiles. `page/src/engine.ts` is the other end.

use std::path::PathBuf;
use std::sync::{Mutex, RwLock};
use std::{num, thread};

use serde::{Deserialize, Serialize};
use star_line_engine::{Progress, Project, Report, Tiles};
use tauri::ipc::Channel;
use tauri::{Builder, Context, Manager, State, Window, Wry, async_runtime, http};
use tauri_plugin_dialog::DialogExt;

/// How many threads stay free for the window while the engine works, so that moving the picture stays smooth.
const THREADS_FOR_THE_WINDOW: usize = 2;

/// The app, ready to run.
pub fn builder() -> Builder<Wry> {
    let threads = thread::available_parallelism().map_or(1, num::NonZero::get);
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads.saturating_sub(THREADS_FOR_THE_WINDOW).max(1))
        .build_global()
        .expect("nothing has used the threads yet");

    Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Shown::default())
        .invoke_handler(tauri::generate_handler![choose_folder, stack_photos])
        .register_asynchronous_uri_scheme_protocol("tile", |app, request, responder| {
            let app = app.app_handle().clone();
            async_runtime::spawn_blocking(move || {
                let tile = app.state::<Shown>().tile(request.uri().path());
                responder.respond(answer(tile));
            });
        })
}

/// The page and the settings in `tauri.conf.json`.
pub fn context() -> Context<Wry> {
    tauri::generate_context!()
}

/// The picture in the window.
#[derive(Default)]
struct Shown {
    picture: RwLock<Option<(u32, Tiles)>>,
    /// Held during a stack, because two at once could need more memory than there is.
    working: Mutex<()>,
}

/// What the page needs to know to show a picture.
#[derive(Serialize)]
struct Picture {
    /// Tells it from the pictures before it, so that their tiles can't be mixed up.
    number: u32,
    tile_size: usize,
    sizes: Vec<(usize, usize)>,
}

#[derive(Serialize)]
struct Stacked {
    picture: Picture,
    report: Report,
}

/// What the page wants to be stacked. See [`Project`].
#[derive(Deserialize)]
struct Wanted {
    photos: PathBuf,
    leave_out: Vec<String>,
    bring_back: Vec<String>,
}

/// Lets the user choose a folder. `None` if they change their mind.
#[tauri::command]
async fn choose_folder(window: Window) -> Result<Option<PathBuf>, String> {
    let dialog = window.dialog().file().set_parent(&window);
    let folder = dialog.blocking_pick_folder();
    let path = folder.map(|folder| folder.into_path());
    path.transpose().map_err(|reason| reason.to_string())
}

/// Stacks the photos of a folder and gets the picture ready to be shown.
#[tauri::command(async)]
fn stack_photos(
    project: Wanted,
    progress: Channel<Progress>,
    shown: State<'_, Shown>,
) -> Result<Stacked, String> {
    let _working = shown.working.lock().expect("no stack has panicked");
    let project = Project {
        leave_out: project.leave_out,
        bring_back: project.bring_back,
        ..Project::new(project.photos)
    };
    let tell = |now| {
        // Nobody listens any more if the page was closed.
        progress.send(now).ok();
    };
    let (picture, report) =
        star_line_engine::stack(&project, None, tell).map_err(|reason| reason.to_string())?;
    Ok(Stacked {
        picture: shown.replace(Tiles::new(picture)),
        report,
    })
}

impl Shown {
    fn replace(&self, tiles: Tiles) -> Picture {
        let mut picture = self.picture.write().expect("nothing panics with it");
        let number = picture.as_ref().map_or(0, |(number, _)| *number) + 1;
        let sizes = tiles.sizes();
        *picture = Some((number, tiles));
        Picture {
            number,
            tile_size: Tiles::SIZE,
            sizes,
        }
    }

    /// The tile that a path like `/1/0/3/2` asks for: the picture's number, the copy, the column and the row.
    fn tile(&self, path: &str) -> Option<Vec<u8>> {
        let mut numbers = path.split('/').skip(1).map(str::parse);
        let mut next = || numbers.next()?.ok();
        let (wanted, copy, column, row) = (next()?, next()?, next()?, next()?);
        let picture = self.picture.read().expect("nothing panics with it");
        let (number, tiles) = picture.as_ref()?;
        (*number as usize == wanted).then(|| tiles.tile(copy, column, row))?
    }
}

fn answer(tile: Option<Vec<u8>>) -> http::Response<Vec<u8>> {
    let status = match tile {
        Some(_) => http::StatusCode::OK,
        None => http::StatusCode::NOT_FOUND,
    };
    http::Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/octet-stream")
        // Tiles have an address of their own, and only the page in the window can ask for them.
        .header(http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        // Photos are never left behind in the window's cache.
        .header(http::header::CACHE_CONTROL, "no-store")
        .body(tile.unwrap_or_default())
        .expect("the headers are valid")
}
