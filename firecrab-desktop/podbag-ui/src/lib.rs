//! The UI layer of Podbag Desktop: a small immediate-mode UI framework on winit
//! (windows and input), wgpu (drawing) and glyphon / cosmic-text (text).
//!
//! An app implements `ui::UiApp`: its `ui()` paints the whole window every frame
//! with the `widgets`, and widgets report clicks, keys and drags as they paint.
//! `App::run` opens the window and runs the event loop. See README.md.

mod app;
pub mod focus;
mod geom;
mod gpu;
mod host;
pub mod icons;
pub mod image;
mod image_gpu;
mod input;
mod live;
#[cfg(target_os = "macos")]
mod macos;
mod paint;
mod raw;
mod scene;
pub mod selection;
pub mod testing;
mod text;
mod text_input;
pub mod ui;
mod virtual_list;
pub mod widgets;
mod window_frame;

pub use app::{App, Proxy, WindowOptions};
pub use focus::FocusKind;
pub use geom::{Color, Point, Rect, rgb, rgba};
pub use gpu::open_device;
pub use host::{Cx, Event, NavButton, Synthetic, View, WindowRequest};
pub use image::{Image, ImageData};
pub use input::{Clipboard, KeyPress, ScrollDelta, shortcut_letter, shortcut_modifier};
pub use live::{LiveImage, PixelFormat};
pub use paint::Paint;
pub use raw::{Raw, RawButton};
pub use scene::{Id, Scene, layer};
pub use text::{
    EditBuffer, Fonts, LINE_HEIGHT, TextLayout, TextStyle, TextSystem, load_fonts, split_lines,
};
pub use text_input::TextInput;
pub use virtual_list::VirtualList;
pub use window_frame::WindowFrame;
pub use winit;
pub use winit::keyboard::{ModifiersState, NamedKey};
pub use winit::window::CursorIcon;
