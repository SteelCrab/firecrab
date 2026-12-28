use std::io::{self, Read, Write};

use lz4_flex::block;
use serde::{Serialize, de::DeserializeOwned};

use crate::{Guest, Host, MAX_CONTROL, MAX_PACKET, broken, limit, tile};

const RECT: u8 = 4;
const SHOW: u8 = 5;
const CURSOR: u8 = 9;
const DATA: u8 = 13;
const SEEN: u8 = 36;
const MOVE: u8 = 37;

pub(super) fn read(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let len = u32::from_le_bytes(take(from)?) as usize;
    let size = len.checked_sub(1).ok_or_else(broken)?;
    limit(len <= MAX_PACKET)?;
    let [kind] = take(from)?;
    if matches!(kind, 1..=3 | 6..=8 | 10..=12 | 14 | 32..=35 | 38..=47) {
        limit(size <= MAX_CONTROL)?;
    }
    let mut body = vec![0; size];
    from.read_exact(&mut body)?;
    Ok((kind, body))
}

pub(super) fn control<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    if body.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
        return Err(broken());
    }
    serde_json::from_slice(body).map_err(|_| broken())
}

pub(super) fn json(to: &mut impl Write, kind: u8, body: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(body).map_err(|_| broken())?;
    limit(bytes.len() <= MAX_CONTROL)?;
    send(to, kind, &bytes, &[])
}

fn send(to: &mut impl Write, kind: u8, head: &[u8], tail: &[u8]) -> io::Result<()> {
    let len = 1 + head.len() + tail.len();
    limit(len <= MAX_PACKET)?;
    to.write_all(&(len as u32).to_le_bytes())?;
    to.write_all(&[kind])?;
    to.write_all(head)?;
    to.write_all(tail)
}

fn take<const N: usize>(from: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn word(bytes: &mut &[u8]) -> io::Result<u16> {
    Ok(u16::from_le_bytes(take(bytes)?))
}

fn number(bytes: &mut &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(take(bytes)?))
}

fn end(bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() {
        Ok(())
    } else {
        Err(broken())
    }
}

fn pixels(w: u16, h: u16, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut result = vec![0; tile(w, h)?];
    let count = block::decompress_into(bytes, &mut result).map_err(|_| broken())?;
    if count != result.len() {
        return Err(broken());
    }
    Ok(result)
}

fn data(serial: u32, last: u8, bytes: &[u8], to: &mut impl Write) -> io::Result<()> {
    let mut head = [0; 5];
    head[..4].copy_from_slice(&serial.to_le_bytes());
    head[4] = last;
    send(to, DATA, &head, bytes)
}

fn chunk(mut body: &[u8]) -> io::Result<(u32, u8, Vec<u8>)> {
    let serial = number(&mut body)?;
    let [last] = take(&mut body)?;
    if last > 2 {
        return Err(broken());
    }
    Ok((serial, last, body.to_vec()))
}

impl Guest {
    pub(super) fn binary(kind: u8, mut body: &[u8]) -> io::Result<Option<Self>> {
        Ok(Some(match kind {
            RECT => {
                let id = number(&mut body)?;
                let x = word(&mut body)?;
                let y = word(&mut body)?;
                let w = word(&mut body)?;
                let h = word(&mut body)?;
                Self::Rect {
                    id,
                    x,
                    y,
                    w,
                    h,
                    bgra: pixels(w, h, body)?,
                }
            }
            SHOW => {
                let packet = Self::Show {
                    id: number(&mut body)?,
                    seq: number(&mut body)?,
                    pw: word(&mut body)?,
                    ph: word(&mut body)?,
                    w: word(&mut body)?,
                    h: word(&mut body)?,
                };
                end(body)?;
                packet
            }
            CURSOR => {
                let w = word(&mut body)?;
                let h = word(&mut body)?;
                let hot_x = word(&mut body)?;
                let hot_y = word(&mut body)?;
                let [scale] = take(&mut body)?;
                Self::CursorPicture {
                    w,
                    h,
                    hot_x,
                    hot_y,
                    scale,
                    bgra: pixels(w, h, body)?,
                }
            }
            DATA => {
                let (serial, last, bytes) = chunk(body)?;
                Self::Data {
                    serial,
                    last: last != 0,
                    aborted: last == 2,
                    bytes,
                }
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn write_binary(&self, to: &mut impl Write) -> io::Result<()> {
        let mut head = Vec::with_capacity(16);
        match self {
            Self::Rect {
                id,
                x,
                y,
                w,
                h,
                bgra,
            } => {
                head.extend(id.to_le_bytes());
                for n in [x, y, w, h] {
                    head.extend(n.to_le_bytes());
                }
                send(to, RECT, &head, &block::compress(bgra))
            }
            Self::Show {
                id,
                seq,
                pw,
                ph,
                w,
                h,
            } => {
                head.extend(id.to_le_bytes());
                head.extend(seq.to_le_bytes());
                for n in [pw, ph, w, h] {
                    head.extend(n.to_le_bytes());
                }
                send(to, SHOW, &head, &[])
            }
            Self::CursorPicture {
                w,
                h,
                hot_x,
                hot_y,
                scale,
                bgra,
            } => {
                for n in [w, h, hot_x, hot_y] {
                    head.extend(n.to_le_bytes());
                }
                head.push(*scale);
                send(to, CURSOR, &head, &block::compress(bgra))
            }
            Self::Data {
                serial,
                last,
                aborted,
                bytes,
            } => data(
                *serial,
                if *aborted { 2 } else { u8::from(*last) },
                bytes,
                to,
            ),
            _ => Err(broken()),
        }
    }
}

impl Host {
    pub(super) fn binary(kind: u8, mut body: &[u8]) -> io::Result<Option<Self>> {
        let packet = match kind {
            SEEN => Self::Seen {
                id: number(&mut body)?,
                seq: number(&mut body)?,
            },
            MOVE => Self::Move {
                id: number(&mut body)?,
                x: f32::from_le_bytes(take(&mut body)?),
                y: f32::from_le_bytes(take(&mut body)?),
            },
            DATA => {
                let (serial, last, bytes) = chunk(body)?;
                if last == 2 {
                    return Err(broken());
                }
                return Ok(Some(Self::Data {
                    serial,
                    last: last == 1,
                    bytes,
                }));
            }
            _ => return Ok(None),
        };
        end(body)?;
        Ok(Some(packet))
    }

    pub(super) fn write_binary(&self, to: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Seen { id, seq } => send(to, SEEN, &id.to_le_bytes(), &seq.to_le_bytes()),
            Self::Move { id, x, y } => {
                let mut head = [0; 12];
                head[..4].copy_from_slice(&id.to_le_bytes());
                head[4..8].copy_from_slice(&x.to_le_bytes());
                head[8..].copy_from_slice(&y.to_le_bytes());
                send(to, MOVE, &head, &[])
            }
            Self::Data {
                serial,
                last,
                bytes,
            } => data(*serial, u8::from(*last), bytes, to),
            _ => Err(broken()),
        }
    }
}
