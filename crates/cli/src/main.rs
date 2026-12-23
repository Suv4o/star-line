//! Star Line's command-line tool: a thin layer over the engine.

use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use star_line_engine::{Doubt, Hardware, Order, Project, Reason, Report, Source};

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
        /// The folder for the results: stack.tif and report.json. Earlier results in it are replaced
        #[arg(long, value_name = "FOLDER")]
        out: PathBuf,
        /// What has to do the work. Without this, the graphics card does it if there is one, and
        /// otherwise the processor. The picture is the same, but with RAW files the graphics card is
        /// several times faster
        #[arg(long, value_name = "HARDWARE")]
        on: Option<On>,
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
    let Command::Stack { input, out, on } = Arguments::parse().command;

    let project = if input.is_file() {
        Project::open(&input)?
    } else {
        Project::new(input)
    };
    project.check_results_folder(&out)?;

    let (picture, report) = star_line_engine::stack(&project, on.map(Hardware::from), |_| {})?;

    if !out.is_dir() {
        fs::create_dir(&out).with_context(|| format!("can't create {}", out.display()))?;
    }
    picture.write_tiff(&out.join("stack.tif"))?;
    report.write(&out.join("report.json"))?;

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
    println!("Order: {}", order(&report.order));
    for doubt in &report.order.doubts {
        println!(
            "The order isn't certain: {}",
            reason_for(*doubt, &report.order)
        );
    }
    if !report.clock_changes.is_empty() {
        println!("The camera's clock was changed during the sequence. The report says where");
    }
    if let Some(breaks) = breaks(&report) {
        println!("Breaks in the sequence: {breaks}. The report lists them");
    }
    let left_out = |is_reason: fn(&Reason) -> bool| {
        let photos = report.frames_left_out.iter();
        photos.filter(|photo| is_reason(&photo.reason)).count()
    };
    let copies = left_out(|reason| matches!(reason, Reason::SameFrame { .. }));
    if copies > 0 {
        println!(
            "Not used, because they show the same as another: {copies} photos. The report lists them"
        );
    }
    let from_others = left_out(|reason| matches!(reason, Reason::OtherCamera));
    if from_others > 0 {
        println!(
            "Not used, because another camera took them: {from_others} photos. The report lists them"
        );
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

fn order(order: &Order) -> String {
    let from = match order.from {
        Source::CaptureTime => "by capture time",
        Source::ShutterCount => "by shutter count",
        Source::FileNumbers => "by file number",
        Source::FileNames => "by file name",
    };
    let others: Vec<_> = order
        .confirmed_by
        .iter()
        .map(|&source| name(source))
        .collect();
    if others.is_empty() {
        from.to_owned()
    } else {
        format!("{from}, confirmed by {}", others.join(" and "))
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
            "the capture times contradict the camera's counters or the file names".to_owned()
        }
        Doubt::TimeUnknown => "some photos don't say when they were taken".to_owned(),
        Doubt::SameTime => {
            "some photos have the same capture time, and only their names tell them apart".to_owned()
        }
        Doubt::Overlap => {
            "some photos start before the one before them ended, as if there were two cameras or the \
             clock was wrong"
                .to_owned()
        }
    }
}

/// Counts the pauses and the missing frames. `None` if there are none.
fn breaks(report: &Report) -> Option<String> {
    let (mut pauses, mut missing, mut unknown) = (0_u64, 0_u64, 0_u64);
    for one in &report.breaks {
        if one.pause_seconds > Some(0.0) {
            pauses += 1;
        }
        match one.missing_frames {
            Some(frames) => missing += u64::from(frames),
            None => unknown += 1,
        }
    }
    let count = |number, one: &str, more: &str| match number {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{number} {more}")),
    };
    let counts = [
        count(pauses, "pause", "pauses"),
        count(missing, "missing frame", "missing frames"),
        count(
            unknown,
            "pause or missing frame",
            "pauses or missing frames",
        ),
    ];
    let counts: Vec<_> = counts.into_iter().flatten().collect();
    (!counts.is_empty()).then(|| counts.join(", "))
}
