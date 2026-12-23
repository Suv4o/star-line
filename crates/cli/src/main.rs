//! Star Line's command-line tool: a thin layer over the engine.

use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use star_line_engine::{Hardware, Project};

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
