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
#[cfg(any(test, feature = "window"))]
pub(crate) mod quit;
#[cfg(feature = "window")]
pub(crate) use display::quit_windows;
mod read;
mod running;
pub(crate) mod search;
mod server;

pub use act::{Job, Status};
pub use desktop::Icon;
pub use display::{Display, Ended, Window, WindowHost, end_all};
pub use launch::Document;
pub use model::*;
pub use query::Apps;
