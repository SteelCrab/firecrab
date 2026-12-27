//! Length includes the kind. Controls are UTF-8 JSON. A frame is little endian
//! id:u64, full:u8, then repeated x,y,w,h:u16, compressed-size:u32 and BGRX.
use std::io::{self, Read, Write};

use serde_json::Value;

pub const MAX: usize = 8 * 1024 * 1024;
pub const VERSION: u32 = 1;
pub const HELLO: u8 = 1;
pub const FRAME: u8 = 2;
pub const POINTER: u8 = 3;
pub const STATE: u8 = 4;
pub const DONE: u8 = 5;
pub const PROBLEM: u8 = 6;
pub const ACK: u8 = 7;
pub const LOOK: u8 = 8;
pub const HOLD: u8 = 9;
pub const MOVE: u8 = 10;
pub const BUTTON: u8 = 11;
pub const SCROLL: u8 = 12;
pub const KEY: u8 = 13;
pub const TEXT: u8 = 14;
pub const OPEN: u8 = 15;
pub const SIZE: u8 = 16;
pub const WINDOW: u8 = 17;
pub const TOOL: u8 = 32;
pub const CHECK: u8 = 33;
pub const RETIRE: u8 = 34;

pub struct Packet(pub u8, pub Vec<u8>);

impl Packet {
    pub fn json(kind: u8, value: Value) -> Self {
        Self(kind, value.to_string().into_bytes())
    }

    pub fn read(mut from: impl Read, limit: usize) -> io::Result<Self> {
        let mut len = [0; 4];
        from.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if !(1..=limit.min(MAX)).contains(&len) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut kind = [0];
        from.read_exact(&mut kind)?;
        let mut body = vec![0; len - 1];
        from.read_exact(&mut body)?;
        Ok(Self(kind[0], body))
    }

    pub fn write(&self, mut to: impl Write) -> io::Result<()> {
        if self.1.len() >= MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        to.write_all(&((self.1.len() + 1) as u32).to_le_bytes())?;
        to.write_all(&[self.0])?;
        to.write_all(&self.1)?;
        to.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_or_oversized_message_does_not_reach_the_screen() {
        for n in [0, 1, MAX as u32 + 1, u32::MAX] {
            assert!(Packet::read(&n.to_le_bytes()[..], MAX).is_err());
        }
        let mut bytes = vec![];
        Packet(LOOK, vec![1, 2]).write(&mut bytes).unwrap();
        for n in 0..bytes.len() {
            assert!(Packet::read(&bytes[..n], MAX).is_err());
        }
        let packet = Packet::read(&bytes[..], MAX).unwrap();
        assert_eq!((packet.0, packet.1), (LOOK, vec![1, 2]));
    }
}
