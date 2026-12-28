//! The app window protocol. Guest sends pictures and Host sends input.
//! Call Limits::check on each received Guest before applying it.
#![forbid(unsafe_code)]

mod codec;
mod limits;

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use limits::*;

pub const VERSION: u32 = 1;
pub const PREFIX: &str = "fc: ";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Size {
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Args {
    pub sandbox: String,
    pub app: String,
    pub key: String,
    pub lang: String,
    pub terminal: bool,
    pub icon: Option<PathBuf>,
    pub size: Option<Size>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    NoScreen,
    Graphics,
    Limit,
    Broken,
    NoAnswer,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Report {
    Listening,
    Question {
        open: bool,
    },
    Shown,
    // Viewer to parent only. There is no change to Guest or Host packets.
    Windows {
        count: usize,
    },
    Ended {
        code: Option<i32>,
        lines: Vec<String>,
    },
    Size {
        w: u16,
        h: u16,
    },
    Failed {
        why: Failure,
    },
}

impl Report {
    pub fn write(&self, mut to: impl Write) -> io::Result<()> {
        let json = serde_json::to_string(self).map_err(|_| broken())?;
        writeln!(to, "{PREFIX}{json}")
    }

    pub fn parse(line: &str) -> Option<Self> {
        serde_json::from_str(line.strip_prefix(PREFIX)?).ok()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Text,
    Png,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Move,
    Resize,
    Maximize,
    Restore,
    Fullscreen,
    Window,
    Minimize,
    Attention,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// The host can learn one level at a time. None keeps the default symbol.
pub type Levels = (u32, Option<char>, Option<char>, Option<char>, Option<char>);

// Keep each control's number, fields and JSON representation together. Binary
// packets have a separate codec and can never be deserialized from JSON.
macro_rules! packets {
    ($name:ident {
        $($kind:literal $variant:ident { $($(#[$attr:meta])* $field:ident: $ty:ty),* }),* ;
        $($binary:ident { $($part:ident: $value:ty),* }),*
    }) => {
        #[derive(Clone, PartialEq)]
        pub enum $name {
            $($variant { $($field: $ty),* },)*
            $($binary { $($part: $value),* },)*
        }

        // A packet may carry a script, private text or clipboard contents.
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(match self {
                    $(Self::$variant { .. } => stringify!($variant),)*
                    $(Self::$binary { .. } => stringify!($binary),)*
                })
            }
        }

        impl $name {
            /// Unknown kinds are skipped. A closed pipe gives UnexpectedEof.
            pub fn read(mut from: impl Read) -> io::Result<Self> {
                loop {
                    let (kind, body) = codec::read(&mut from)?;
                    let packet = match kind {
                        $($kind => {
                            #[derive(Deserialize)]
                            struct Body { $($(#[$attr])* $field: $ty),* }
                            let Body { $($field),* } = codec::control(&body)?;
                            Self::$variant { $($field),* }
                        },)*
                        _ => match Self::binary(kind, &body).map_err(|e| {
                            if e.kind() == io::ErrorKind::UnexpectedEof { broken() } else { e }
                        })? {
                            Some(packet) => packet,
                            None => continue,
                        }
                    };
                    packet.validate()?;
                    return Ok(packet);
                }
            }

            pub fn write(&self, mut to: impl Write) -> io::Result<()> {
                self.validate()?;
                match self {
                    $(Self::$variant { $($field),* } => {
                        #[derive(Serialize)]
                        struct Body<'a> {
                            $($(#[$attr])* $field: &'a $ty,)*
                            #[serde(skip)]
                            marker: std::marker::PhantomData<&'a ()>,
                        }
                        codec::json(&mut to, $kind, &Body {
                            $($field,)*
                            marker: std::marker::PhantomData,
                        })
                    },)*
                    _ => self.write_binary(&mut to),
                }
            }
        }
    };
}

packets! { Guest {
    1 Hello { version: u32 },
    2 Window { id: u32, title: String, app: String, parent: Option<u32>, frame: bool, min: Size, max: Size },
    3 Popup { id: u32, parent: u32, x: i32, y: i32, w: u16, h: u16 },
    6 Gone { id: u32 },
    7 Ask { id: u32, what: What, edge: Option<Edge> },
    8 Cursor { shape: String },
    10 Field { on: bool, id: u32, rect: Rect, secret: bool },
    11 Copied { types: Vec<Format>, serial: u32 },
    12 Want { serial: u32, #[serde(rename = "type")] format: Format },
    14 Ended { code: Option<i32>, lines: Vec<String> };
    Rect { id: u32, x: u16, y: u16, w: u16, h: u16, bgra: Vec<u8> },
    Show { id: u32, seq: u32, pw: u16, ph: u16, w: u16, h: u16 },
    CursorPicture { w: u16, h: u16, hot_x: u16, hot_y: u16, scale: u8, bgra: Vec<u8> },
    Data { serial: u32, last: bool, aborted: bool, bytes: Vec<u8> }
}}

packets! { Host {
    32 Start { version: u32, dir: String, script: String, user: Option<String> },
    33 Screen { size: Size, scale: u32 },
    34 State { id: u32, size: Option<Size>, active: bool, maximized: bool, fullscreen: bool, asleep: bool, scale: u32, room: Rect },
    35 Shut { id: u32 },
    38 Leave {},
    39 Button { button: u32, down: bool },
    40 Scroll { x: f32, y: f32, steps_x: i32, steps_y: i32, end: bool },
    41 Key { code: u32, down: bool },
    42 Mods { shift: bool, ctrl: bool, alt: bool, #[serde(rename = "super")] logo: bool, level3: bool, caps: bool, num: bool },
    43 Layout { keys: Vec<Levels> },
    44 Preedit { text: String, cursor: i32 },
    45 Commit { text: String },
    47 Refresh {},
    46 Offer { types: Vec<Format>, serial: u32 },
    12 Want { serial: u32, #[serde(rename = "type")] format: Format };
    Seen { id: u32, seq: u32 },
    Move { id: u32, x: f32, y: f32 },
    Data { serial: u32, last: bool, bytes: Vec<u8> }
}}

#[cfg(test)]
mod tests;
