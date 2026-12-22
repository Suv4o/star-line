//! Star Line's engine. It does all the image work and knows nothing about windows: a [`Project`] goes
//! in, and a [`Picture`] and a [`Report`] come out.

mod error;
mod photo;
mod picture;
mod project;
mod report;
mod results;
mod srgb;
mod stack;

pub use error::Error;
pub use picture::Picture;
pub use project::Project;
pub use report::Report;
pub use stack::stack;
