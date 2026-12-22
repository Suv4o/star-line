//! Star Line's command-line tool: a thin layer over the engine.

use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use star_line_engine::Project;

/// Turns a night of photos into one star-trail picture.
#[derive(Parser)]
#[command(name = "star-line", version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Stack a folder of TIFF or JPEG photos into one picture
    Stack {
        /// The folder with the photos, or a project file. Nothing in the photo folder is changed
        input: PathBuf,
        /// The folder for the results: stack.tif and report.json. Earlier results in it are replaced
        #[arg(long, value_name = "FOLDER")]
        out: PathBuf,
    },
}

fn main() -> anyhow::Result<()> {
    let Command::Stack { input, out } = Arguments::parse().command;

    let project = if input.is_file() {
        Project::open(&input)?
    } else {
        Project::new(input)
    };
    project.check_results_folder(&out)?;

    let (picture, report) = star_line_engine::stack(&project)?;

    if !out.is_dir() {
        fs::create_dir(&out).with_context(|| format!("can't create {}", out.display()))?;
    }
    picture.write_tiff(&out.join("stack.tif"))?;
    report.write(&out.join("report.json"))?;

    println!(
        "Stacked {} frames in {:.1} s. The picture and the report are in {}",
        report.frames_used.len(),
        report.stacking_seconds,
        out.display()
    );
    if !report.files_ignored.is_empty() {
        println!(
            "Not used, because they aren't TIFF or JPEG: {} files. The report lists them",
            report.files_ignored.len()
        );
    }
    Ok(())
}
