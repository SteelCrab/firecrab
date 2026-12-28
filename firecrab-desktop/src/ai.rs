//! Sandbox chats shared by the window, terminal and browser.

mod account;
pub mod acp;
pub mod catalog;
pub mod claude;
pub mod codex;
mod desk;
mod driver;
mod host;
mod model;
pub mod prose;
mod rights;
mod sample;
pub mod screen;
pub mod setup;
mod store;
mod talk;
pub mod versions;
pub mod view;
pub mod wire;
mod worker;

pub use catalog::{Engine, Provider, SignIn};
pub use desk::{CodeState, Desk};
pub use driver::Out;
pub use host::*;
pub use model::*;
pub use rights::*;
pub use sample::{Run, Sample};
pub use store::*;
pub use talk::*;
