//! Star Line's engine. It does all the image work and knows nothing about windows: a [`Project`] goes
//! in, and a [`Picture`] and a [`Report`] come out. [`Tiles`] are what a window needs to show the picture.

mod balance;
mod coarse;
mod cut_off;
mod demosaic;
mod details;
mod duplicates;
mod error;
mod exposure;
mod finish;
mod glow;
mod graphics_card;
mod known_stars;
mod least_squares;
mod lens;
mod names;
mod order;
mod paths;
mod photo;
mod picture;
mod processor;
mod project;
mod raw;
mod read_ahead;
mod report;
mod results;
mod sequence;
mod sky_model;
mod srgb;
mod stack;
mod stars;
mod steps;
mod tiles;

pub use error::Error;
pub use exposure::SettingsChange;
pub use lens::{Lens, Projection};
pub use order::{Doubt, Order, Source};
pub use picture::Picture;
pub use project::Project;
pub use report::{Camera, LeftOutFrame, Reason, Report, StepSeconds};
pub use sky_model::{Assumed, NoSkyModel, SkyModel, UnconfirmedStep};
pub use stack::{Hardware, Progress, Step, stack};
pub use steps::{Break, ClockChange};
pub use tiles::Tiles;
