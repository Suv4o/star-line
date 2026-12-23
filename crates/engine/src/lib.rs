//! Star Line's engine. It does all the image work and knows nothing about windows: a [`Project`] goes
//! in, and a [`Picture`] and a [`Report`] come out. [`Tiles`] are what a window needs to show the picture.

mod cut_off;
mod demosaic;
mod error;
mod graphics_card;
mod photo;
mod picture;
mod processor;
mod project;
mod raw;
mod read_ahead;
mod report;
mod results;
mod srgb;
mod stack;
mod tiles;

pub use error::Error;
pub use picture::Picture;
pub use project::Project;
pub use report::{Camera, Report, StepSeconds};
pub use stack::{Hardware, Progress, stack};
pub use tiles::Tiles;
