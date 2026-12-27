//! Linux applications. A caller owns one sandbox for one boot.

mod act;
mod desktop;
mod display;
pub mod install;
mod launch;
pub mod launchers;
mod lists;
pub mod mock;
mod model;
mod query;
mod read;
mod running;
pub(crate) mod search;

pub use act::{Job, Status};
pub use desktop::{Format, Icon};
pub use display::Display;
pub use launch::{Document, Window};
pub use model::*;
pub use query::Apps;
