//! Star Line's command-line tool: a thin layer over the engine.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use star_line_engine::{
    Assumed, Break, CameraMovement, ClockChange, Doubt, Hardware, MoveKind, NoSkyModel, Order,
    Project, Reason, Report, SettingsChange, Source,
};

const ISSUES: &str = "https://github.com/Suv4o/star-line/issues";

/// Turns a night of photos into one star-trail picture.
#[derive(Parser)]
#[command(name = "star-line", version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Stack a folder of RAW, TIFF or JPEG photos into one picture
    Stack {
        /// The folder with the photos, or a project file. Nothing in the photo folder is changed
        input: PathBuf,
        /// The folder for the results: stack.tif and report.json, and paths.tif and skyline.tif if you ask
        /// for them. Earlier results in it are replaced
        #[arg(long, value_name = "FOLDER")]
        out: PathBuf,
        /// What has to do the work. Without this, the graphics card does it if there is one, and
        /// otherwise the processor. The picture is the same, but with RAW files the graphics card is
        /// several times faster
        #[arg(long, value_name = "HARDWARE")]
        on: Option<On>,
        /// Also write paths.tif: the picture with green dashed lines where the sky model says that bright
        /// stars went. If it is right, they lie on the trails
        #[arg(long)]
        draw_paths: bool,
        /// Also write skyline.tif: the picture with everything tinted red that was found to be foreground
        #[arg(long)]
        draw_skyline: bool,
        /// Make a plain stack, to compare with: the brightest light at each point, with nothing evened out
        /// or taken away
        #[arg(long)]
        plain: bool,
        /// With --plain: if the camera moved, turn the frames back, as in any other stack. Then you can compare
        /// the two point by point
        #[arg(long, requires = "plain")]
        straighten: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum On {
    GraphicsCard,
    Processor,
}

impl From<On> for Hardware {
    fn from(on: On) -> Self {
        match on {
            On::GraphicsCard => Hardware::GraphicsCard,
            On::Processor => Hardware::Processor,
        }
    }
}

fn main() -> anyhow::Result<()> {
    let Command::Stack {
        input,
        out,
        on,
        draw_paths,
        draw_skyline,
        plain,
        straighten,
    } = Arguments::parse().command;

    let mut project = if input.is_file() {
        Project::open(&input)?
    } else {
        Project::new(input)
    };
    project.plain |= plain;
    project.straighten |= straighten;
    project.check_results_folder(&out)?;

    let (mut picture, report) = star_line_engine::stack(&project, on.map(Hardware::from), |_| {})?;

    if !out.is_dir() {
        fs::create_dir(&out).with_context(|| format!("can't create {}", out.display()))?;
    }
    picture.write_tiff(&out.join("stack.tif"))?;
    report.write(&out.join("report.json"))?;
    // Drawings from an earlier stack don't belong to this one.
    let [paths, skyline] = ["paths.tif", "skyline.tif"].map(|name| out.join(name));
    for drawing in [&paths, &skyline] {
        match fs::remove_file(drawing) {
            Err(reason) if reason.kind() != ErrorKind::NotFound => {
                return Err(reason).with_context(|| format!("can't replace {}", drawing.display()));
            }
            _ => {}
        }
    }

    println!(
        "Stacked {} frames in {:.1} s on {}. The picture and the report are in {}",
        report.frames_used.len(),
        report.stacking_seconds,
        report.graphics_card.as_deref().unwrap_or("the processor"),
        out.display()
    );
    if let Some(reason) = &report.graphics_card_trouble {
        println!(
            "The graphics card couldn't do the work, so the processor did. The picture is the same, it \
             only took longer. The reason: {reason}"
        );
    }
    for camera in &report.cameras {
        if camera.tested {
            println!("Camera: {}, tested", camera.name);
        } else {
            println!(
                "Camera: {}, not tested yet. If something looks wrong, please report it: {ISSUES}",
                camera.name
            );
        }
    }
    if !report.photos_are_raw {
        println!(
            "The photos are TIFF or JPEG files. They keep less of the stars' light and colour than RAW files, and \
             their white balance is fixed. If you have the RAW files, stack those"
        );
    }
    println!("Order: {}", order(&report.order));
    for doubt in &report.order.doubts {
        println!(
            "The order isn't certain: {}",
            reason_for(*doubt, &report.order)
        );
    }
    let is_clock_changed = |change: &ClockChange| report.is_in_sequence(&change.between);
    if report.clock_changes.iter().any(is_clock_changed) {
        println!("The camera's clock was changed during the sequence. The report says where");
    }
    if let Some(breaks) = breaks(&report) {
        println!("Breaks in the sequence: {breaks}. The report lists them");
    }
    match &report.camera_movement {
        Some(movement) => {
            if let Some(moves) = camera_moves(movement) {
                println!("{moves}. The report lists when it moved");
            }
        }
        // Nobody asked.
        None if project.plain && !project.straighten => {}
        None => println!(
            "Nobody can tell whether the camera moved. That takes at least three photos, steady land with \
             no fog in front of it, enough stars, and a camera that didn't turn too far. All frames stay as they are"
        ),
    }
    if let Some([first, last]) = &report.night_sky_from {
        if let Some(changes) = settings_changes(&report) {
            println!("{changes}. The report lists what was found");
        }
        println!("The night sky below the trails comes from the frames {first} to {last}");
    }
    match &report.skyline {
        Some(found) if draw_skyline => {
            let mut picture = picture.clone();
            found.draw(&mut picture);
            picture.write_tiff(&skyline)?;
            println!("The foreground is tinted in skyline.tif");
        }
        None if draw_skyline => {
            let reason = match report.sky_model {
                _ if project.plain => "a plain stack has no foreground of its own",
                None => "that takes the sky model",
                Some(_) => "too few stars show where the sky ends",
            };
            println!("There is no skyline.tif, because {reason}");
        }
        _ => {}
    }
    if let Some(model) = &report.sky_model {
        println!(
            "Sky model: stars are typically within {:.2} pixels of where it puts them",
            model.typical_error
        );
        if let Some(step) = model.unconfirmed_steps.first() {
            let [before, after] = &step.between;
            let assumed = match step.assumed {
                Assumed::CameraClock => "the camera's clock is believed",
                Assumed::UsualTime => "the usual time is assumed",
                Assumed::WhatIsLeft => "it is what the steps next to it leave",
            };
            println!(
                "The stars don't show how long it was from {before} to {after}, so {assumed}. Maybe there were \
                 clouds, or the camera was moved{}",
                match model.unconfirmed_steps.len() - 1 {
                    0 => String::new(),
                    more => format!(". The report lists {more} more"),
                }
            );
        }
        if draw_paths {
            model.draw_paths(&mut picture);
            picture.write_tiff(&paths)?;
            println!("The paths it predicts are drawn in paths.tif");
        }
    }
    if let Some(reason) = report.no_sky_model_because {
        let reason = match reason {
            NoSkyModel::TooFewFrames => "it takes at least 3 frames",
            NoSkyModel::NoCaptureTimes => {
                "too few photos say when they were taken, or the clock was changed between them"
            }
            NoSkyModel::TooFewStars => "too few stars can be followed from frame to frame",
        };
        println!(
            "No sky model, because {reason}. The stack is complete, only what needs the model is left out"
        );
    }
    for (reason, photos) in left_out(&report) {
        let photos = count(photos, "photo", "photos");
        println!("Not used, because {reason}: {photos}. The report lists them");
    }
    if !report.frames_brought_back.is_empty() {
        let photos = count(report.frames_brought_back.len() as u64, "photo", "photos");
        println!("Used, because the project brings them back: {photos}. The report lists them");
    }
    if !report.files_ignored.is_empty() {
        let wanted = if report.cameras.is_empty() {
            "TIFF or JPEG"
        } else {
            "RAW files"
        };
        println!(
            "Not used, because they aren't {wanted}: {} files. The report lists them",
            report.files_ignored.len()
        );
    }
    Ok(())
}

/// What was done about changes of the exposure time, the aperture and the ISO, and about frames that were cut short.
/// `None` without any.
fn settings_changes(report: &Report) -> Option<String> {
    let mut cut_short: Vec<_> = (report.settings_changes.iter())
        .filter_map(|change| change.cut_short.as_ref())
        .collect();
    cut_short.dedup();
    let cut_short = match cut_short.len() as u64 {
        0 => None,
        frames => Some(format!(
            "{} cut short",
            count(frames, "frame was", "frames were")
        )),
    };
    let is_change = |change: &&SettingsChange| change.cut_short.is_none();
    let changed = report.settings_changes.iter().filter(is_change).count();
    let changes = report.settings_changes.len();
    let by_settings = report
        .settings_changes
        .iter()
        .filter(|change| change.by_stars.is_none());
    let how = match by_settings.count() {
        0 => "The stars show by how much the light changed, and the trails are evened out".to_owned(),
        some if some == changes => {
            "The trails are evened out, but too few stars can be compared, so the settings are believed".to_owned()
        }
        some => format!(
            "The trails are evened out by the stars, but at {some} of the changes too few stars can be compared, so \
             the settings are believed"
        ),
    };
    let times = match changed {
        0 => return cut_short.map(|cut_short| format!("{cut_short}. {how}")),
        some => times(some),
    };
    let cut_short = cut_short.map(|cut_short| format!(", and {cut_short}"));
    let cut_short = cut_short.unwrap_or_default();
    Some(format!(
        "The settings were changed {times}{cut_short}. {how}"
    ))
}

/// How the camera moved, and what was done about it. `None` if no frame had to be straightened.
fn camera_moves(movement: &CameraMovement) -> Option<String> {
    let kinds = [MoveKind::Bump, MoveKind::Drift].map(|kind| {
        let moves = movement.moves.iter().filter(|one| one.kind == kind);
        let moves: Vec<_> = moves.map(|one| one.pixels).collect();
        let most = moves.iter().copied().fold(0.0, f64::max);
        let what = match kind {
            MoveKind::Bump => format!("was bumped {}", times(moves.len())),
            MoveKind::Drift => "moved slowly".to_owned(),
        };
        let up_to = if moves.len() > 1 { "up to " } else { "" };
        (!moves.is_empty()).then(|| format!("{what}, by {up_to}{most:.1} pixels"))
    });
    let kinds: Vec<_> = kinds.into_iter().flatten().collect();
    if kinds.is_empty() {
        return None;
    }
    let turned = movement.straightened.len() as u64;
    let edge = match movement.cropped_to {
        Some(_) => ", and the edge that isn't in all of them is cut off",
        None => "",
    };
    Some(format!(
        "The camera {}. {} straightened{edge}",
        kinds.join(", and it "),
        count(turned, "frame is", "frames are")
    ))
}

fn order(order: &Order) -> String {
    let others = order.confirmed_by.iter().map(|&source| name(source));
    let others: Vec<_> = others.collect();
    let from = name(order.from);
    if others.is_empty() {
        format!("from {from}")
    } else {
        format!("from {from}, confirmed by {}", others.join(" and "))
    }
}

fn name(source: Source) -> &'static str {
    match source {
        Source::CaptureTime => "the capture times",
        Source::ShutterCount => "the shutter count",
        Source::FileNumbers => "the file numbers",
        Source::FileNames => "the file names",
    }
}

fn reason_for(doubt: Doubt, order: &Order) -> String {
    match doubt {
        Doubt::Unconfirmed => format!(
            "it comes from {} alone, and nothing else confirms it",
            name(order.from)
        ),
        Doubt::Contradiction => {
            "the capture times, the camera's counters and the file names contradict each other"
                .to_owned()
        }
        Doubt::Incomplete => {
            "some photos don't say enough about when they were taken".to_owned()
        }
        Doubt::SameTime => {
            "some photos have the same capture time, and only their names tell them apart".to_owned()
        }
        Doubt::TooFarApart => {
            "more than a day passes between two photos, as if the camera's clock had been changed"
                .to_owned()
        }
        Doubt::Overlap => {
            "some photos start before the one before them ended, as if there were two cameras or the \
             clock was wrong"
                .to_owned()
        }
    }
}

/// Why photos aren't used, and how many for each reason.
fn left_out(report: &Report) -> Vec<(&'static str, u64)> {
    let mut reasons = Vec::<(_, u64)>::new();
    for photo in &report.frames_left_out {
        let reason = match photo.reason {
            Reason::YourChoice => "the project leaves them out",
            Reason::SameFrame { .. } => "they show the same as another",
            Reason::OtherCamera => "another camera took them",
            Reason::MaybeOtherCamera => "another camera may have taken them",
            Reason::TestShot => "they are test shots",
            Reason::StrayFrame => "they aren't part of the sequence",
        };
        match reasons.iter_mut().find(|(other, _)| *other == reason) {
            Some((_, photos)) => *photos += 1,
            None => reasons.push((reason, 1)),
        }
    }
    reasons
}

/// Counts the pauses and the missing frames in the sequence. `None` if there are none.
fn breaks(report: &Report) -> Option<String> {
    let (mut pauses, mut missing, mut unknown) = (0, 0, 0);
    let in_sequence = |one: &&Break| report.is_in_sequence(&one.between);
    for one in report.breaks.iter().filter(in_sequence) {
        if one.pause_seconds > Some(0.0) {
            pauses += 1;
        }
        match one.missing_frames {
            Some(frames) => missing += u64::from(frames),
            None => unknown += 1,
        }
    }
    let counts = [
        (pauses, "pause", "pauses"),
        (missing, "missing frame", "missing frames"),
        (
            unknown,
            "pause or missing frame",
            "pauses or missing frames",
        ),
    ];
    let counts = counts.into_iter().filter(|(number, ..)| *number > 0);
    let counts: Vec<_> = counts
        .map(|(number, one, more)| count(number, one, more))
        .collect();
    (!counts.is_empty()).then(|| counts.join(", "))
}

fn times(number: usize) -> String {
    match number {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        more => format!("{more} times"),
    }
}

fn count(number: u64, one: &str, more: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { more })
}
