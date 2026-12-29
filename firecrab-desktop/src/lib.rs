//! Firecrab in a window, in a terminal (`tui`) and in a browser (`web`). None of them holds
//! a state of its own about sandboxes: they read everything from the `firecrab` command and
//! change everything through it, so they always agree with each other and with the command.
//!
//! The faces share what they know (`session`), what they say (`words`, `guide`, `tips`) and
//! what they remember (`settings`). Only `app`, `appwin`, `icons`, `look`, `macos` and `tray`
//! belong to the window alone.

pub mod ai;
pub mod args;
mod cells;
pub mod cli;
pub mod commands;
pub mod create;
pub mod demo;
pub mod distro;
#[path = "../../firecrab-api-types/src/download.rs"]
pub mod download;
pub mod first;
pub mod folders;
pub mod guest;
pub mod guide;
pub mod hints;
pub mod host;
pub mod identity;
pub mod images;
pub mod lang;
pub mod marks;
pub mod mock;
pub mod nav;
pub mod news;
pub mod plans;
#[cfg(all(test, unix))]
#[path = "../tests/program/mod.rs"]
mod program;
pub mod scene;
pub mod service;
pub mod session;
pub mod settings;
pub mod sizes;
pub mod terminal;
pub mod terminals;
pub mod tips;
pub mod tui;
pub mod web;
pub mod words;

#[cfg(feature = "window")]
pub mod app;
#[cfg(feature = "window")]
pub mod appwin;
#[cfg(feature = "window")]
pub mod icons;
#[cfg(feature = "window")]
pub mod look;
#[cfg(all(feature = "window", target_os = "macos"))]
pub mod macos;
#[cfg(all(
    feature = "window",
    any(
        target_os = "macos",
        windows,
        all(target_os = "linux", feature = "linux-tray")
    )
))]
pub mod tray;

/// Whether this build can have a tray (menu bar) item.
pub const HAS_TRAY: bool = cfg!(all(
    feature = "window",
    any(
        target_os = "macos",
        windows,
        all(target_os = "linux", feature = "linux-tray")
    )
));
