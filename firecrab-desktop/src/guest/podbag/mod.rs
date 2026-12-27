//! Containers in one sandbox. The caller chooses which pages and sandboxes to read.

mod model;
pub use model::*;
mod mock;
mod plan;
pub use mock::{Mock, Switch};
mod read;
pub use read::Guest;
mod act;
mod compose;
mod message;
mod prepare;
