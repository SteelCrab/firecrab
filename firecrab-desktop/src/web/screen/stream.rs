//! Each tab has one frame in flight and one combined change waiting behind it.
use super::super::lock;
use crate::ai::screen::{Picture, Rect};
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Pending {
    status: Option<Vec<u8>>,
    pixels: Option<Picture>,
    region: Option<Rect>,
    pub(super) end: bool,
}

impl Pending {
    pub(super) fn update(&mut self, status: Option<&[u8]>, frame: Option<&Picture>, first: bool) {
        if let Some(data) = status {
            self.status = Some(data.to_vec());
        }
        let Some(frame) = frame else { return };
        if first
            || self
                .pixels
                .as_ref()
                .is_some_and(|p| (p.w, p.h) != (frame.w, frame.h))
        {
            self.region = Some(Rect {
                x: 0,
                y: 0,
                w: frame.w,
                h: frame.h,
            });
        } else {
            for &r in &frame.changed {
                self.region = Some(match self.region {
                    Some(p) => union(p, r),
                    None => r,
                });
            }
        }
        if self.region.is_some() {
            self.pixels = Some(Picture {
                w: frame.w,
                h: frame.h,
                bgrx: frame.bgrx.clone(),
                changed: vec![],
            });
        }
    }

    fn take(&mut self, heartbeat: bool) -> Option<Self> {
        (self.end || heartbeat || self.status.is_some() || self.region.is_some())
            .then(|| std::mem::take(self))
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

// Length includes the kind byte. All integers are little endian.
fn prefix(out: &mut Vec<u8>, len: usize, kind: u8) {
    out.extend_from_slice(&((len + 1) as u32).to_le_bytes());
    out.push(kind);
}

fn encode(out: &mut Vec<u8>, pending: Pending) {
    if let Some(status) = pending.status {
        prefix(out, status.len(), 0);
        out.extend_from_slice(&status);
    }
    if let (Some(frame), Some(r)) = (pending.pixels, pending.region) {
        let stride = usize::from(frame.w) * 4;
        let row = usize::from(r.w) * 4;
        let size = usize::from(r.h) * row;
        out.reserve(size + 17);
        prefix(out, size + 12, 1);
        for n in [frame.w, frame.h, r.x, r.y, r.w, r.h] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        let at = usize::from(r.y) * stride + usize::from(r.x) * 4;
        if row == stride {
            out.extend_from_slice(&frame.bgrx[at..at + size]);
        } else {
            for y in 0..usize::from(r.h) {
                let start = at + y * stride;
                out.extend_from_slice(&frame.bgrx[start..start + row]);
            }
        }
    }
    if out.is_empty() {
        prefix(out, 0, 2);
    }
}

pub(in crate::web) struct Stream {
    pending: Arc<Mutex<Pending>>,
    out: Vec<u8>,
    at: usize,
    next: Instant,
    last: Instant,
}

impl Stream {
    pub(super) fn new(pending: Arc<Mutex<Pending>>, headers: &[&str]) -> Self {
        let now = Instant::now();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n{}\r\n\r\n",
            headers.join("\r\n")
        );
        Self {
            pending,
            out: header.into_bytes(),
            at: 0,
            next: now,
            last: now,
        }
    }

    pub(in crate::web) fn advance(&mut self, socket: &TcpStream, now: Instant) -> io::Result<bool> {
        let mut socket = socket;
        if now.duration_since(self.last) > Duration::from_secs(15) {
            return Ok(false);
        }
        if self.at == self.out.len() {
            match socket.peek(&mut [0]) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
                Ok(_) => return Ok(false),
            }
            if now < self.next {
                return Ok(true);
            }
            let heartbeat = now.duration_since(self.last) >= Duration::from_secs(2);
            let Some(pending) = lock(&self.pending).take(heartbeat) else {
                return Ok(true);
            };
            if pending.end {
                return Ok(false);
            }
            self.out.clear();
            self.at = 0;
            encode(&mut self.out, pending);
            self.next = now + Duration::from_millis(50);
        }
        while self.at < self.out.len() {
            let n = socket.write(&self.out[self.at..])?;
            if n == 0 {
                return Ok(false);
            }
            self.at += n;
            self.last = now;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_tab_sees_all_changes_in_the_newest_picture() {
        let mut p = Pending::default();
        let mut picture = Picture {
            w: 4,
            h: 3,
            bgrx: Arc::from([0u8; 48]),
            changed: vec![Rect {
                x: 1,
                y: 0,
                w: 1,
                h: 1,
            }],
        };
        p.update(None, Some(&picture), false);
        picture.changed[0] = Rect {
            x: 2,
            y: 1,
            w: 1,
            h: 1,
        };
        picture.bgrx = Arc::from(std::array::from_fn::<_, 48, _>(|i| i as u8));
        p.update(None, Some(&picture), false);
        let mut bytes = vec![];
        encode(&mut bytes, p.take(false).unwrap());
        assert_eq!(
            bytes[..17],
            [29, 0, 0, 0, 1, 4, 0, 3, 0, 1, 0, 0, 0, 2, 0, 2, 0]
        );
        assert_eq!(
            bytes[17..],
            [4, 5, 6, 7, 8, 9, 10, 11, 20, 21, 22, 23, 24, 25, 26, 27]
        );
        assert!(p.take(false).is_none());
    }
}
