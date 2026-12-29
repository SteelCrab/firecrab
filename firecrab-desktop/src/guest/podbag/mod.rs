//! Containers in one sandbox. The caller chooses which pages and sandboxes to read.

mod model;
pub use model::*;
mod mock;
mod plan;
pub use mock::{Mock, Switch};
pub(crate) use plan::{name as valid_name, path as valid_path};
mod read;
pub use read::Guest;
mod act;
pub(crate) use act::exec;
mod compose;
mod message;
mod prepare;
