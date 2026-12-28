//! Linux applications. A caller owns one sandbox for one boot.

// Some images disable both binary caches. Opt in just for our read-only apt queries.
macro_rules! apt_read {
    ($command:literal, $args:literal) => {
        concat!(
            $command,
            " -o Dir::Cache::pkgcache=pkgcache.bin -o Dir::Cache::srcpkgcache=srcpkgcache.bin ",
            $args
        )
    };
}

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
pub(crate) use display::rename;
#[cfg(feature = "window")]
pub(crate) use display::{quit_windows, read_name};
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
