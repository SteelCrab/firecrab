use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fc_wire::{Failure, Format, Host, MAX_CONTROL, MAX_PASTE, Rect};
use podbag_ui::ImageData;
use podbag_ui::winit::event::Ime;

use super::Wake;
use super::link::Writer;

#[derive(Default)]
pub(super) struct Field {
    pub secret: bool,
    pub rect: Option<Rect>,
    pub composing: bool,
}

impl Field {
    pub fn clear(&mut self) -> Option<Host> {
        std::mem::take(&mut self.composing).then(|| Host::Preedit {
            text: String::new(),
            cursor: -1,
        })
    }

    pub fn input(&mut self, event: Ime) -> Vec<Host> {
        if self.secret {
            return vec![];
        }
        match event {
            Ime::Enabled => vec![],
            Ime::Disabled => self.clear().into_iter().collect(),
            Ime::Preedit(text, range) => {
                if text.is_empty() || text.len() > MAX_CONTROL / 6 - 32 {
                    return self.clear().into_iter().collect();
                }
                self.composing = true;
                let cursor = range
                    .map(|(start, _)| start)
                    .filter(|&i| text.is_char_boundary(i))
                    .map_or(-1, |i| i as i32);
                vec![Host::Preedit { text, cursor }]
            }
            Ime::Commit(text) => {
                let mut packets: Vec<_> = self.clear().into_iter().collect();
                // Leave room for the JSON object and worst-case escaping.
                let mut rest = text.as_str();
                while !rest.is_empty() {
                    let end = rest.floor_char_boundary(MAX_CONTROL / 6 - 32);
                    packets.push(Host::Commit {
                        text: rest[..end].into(),
                    });
                    rest = &rest[end..];
                }
                packets
            }
        }
    }
}

const GRACE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Access {
    serial: u32,
    current: Arc<AtomicU32>,
    latest: Arc<AtomicU32>,
    counter: Option<fn() -> Option<u64>>,
    seen: Arc<Mutex<Option<u64>>>,
    until: Option<Instant>,
}

impl Access {
    fn offer(&mut self, gesture: Option<Instant>, entering: bool) -> Option<Host> {
        // A new offer cancels the app's native clipboard, including files and cells.
        // A gesture can authorize the previous offer without replacing it.
        let changed =
            self.seen
                .try_lock()
                .is_ok_and(|mut seen| match self.counter.and_then(|read| read()) {
                    Some(count) => seen.replace(count) != Some(count),
                    None => entering,
                });
        if changed {
            self.serial = self.serial.wrapping_add(1).max(1);
            self.latest.store(0, Ordering::Release);
        }
        self.current.store(self.serial, Ordering::Release);
        self.until = gesture.map(|time| time + GRACE);
        changed.then(|| Host::Offer {
            types: vec![Format::Text, Format::Png],
            serial: self.serial,
        })
    }

    fn read_until(&self, serial: u32, now: Instant) -> Option<Instant> {
        self.until.filter(|&until| {
            now <= until && serial != 0 && self.current.load(Ordering::Acquire) == serial
        })
    }

    fn blur(&mut self) {
        self.current.store(0, Ordering::Release);
        self.until = None;
    }
}

struct Copy {
    serial: u32,
    format: Format,
    bytes: Vec<u8>,
}

enum Job {
    Paste {
        serial: u32,
        format: Format,
        until: Option<Instant>,
    },
    Copy(Copy),
}

pub(super) struct Clipboard {
    access: Access,
    jobs: mpsc::SyncSender<Job>,
    copying: Option<Copy>,
}

impl Clipboard {
    pub fn new(
        writer: Writer,
        counter: Option<fn() -> Option<u64>>,
        proxy: podbag_ui::winit::event_loop::EventLoopProxy<Wake>,
    ) -> Result<Self, Failure> {
        let access = Access {
            counter,
            ..Access::default()
        };
        let seen = access.seen.clone();
        let latest = access.latest.clone();
        let current = access.current.clone();
        let (jobs, receive) = mpsc::sync_channel(2);
        thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                // Keep the clipboard owner alive on X11. Opening it can itself be
                // observable, so wait for an authorized request.
                let mut board = None;
                for job in receive {
                    match job {
                        Job::Paste {
                            serial,
                            format,
                            until,
                        } => {
                            let allowed = || {
                                current.load(Ordering::Acquire) == serial
                                    && until.is_some_and(|end| Instant::now() <= end)
                            };
                            let data = if allowed() {
                                read(&mut board, format)
                                    .filter(|bytes| bytes.len() <= MAX_PASTE && allowed())
                                    .unwrap_or_default()
                            } else {
                                Vec::new()
                            };
                            if let Err(why) = paste(&writer, serial, &data) {
                                let _ = proxy.send_event(Wake::Failed(why));
                                return;
                            }
                        }
                        Job::Copy(copy) => {
                            if let Ok(mut seen) = seen.lock()
                                && current.load(Ordering::Acquire) != 0
                                && latest.load(Ordering::Acquire) == copy.serial
                                && write(&mut board, copy).is_some()
                            {
                                *seen = counter.and_then(|read| read());
                            }
                        }
                    }
                }
            })
            .map_err(|_| Failure::NoAnswer)?;
        Ok(Self {
            access,
            jobs,
            copying: None,
        })
    }

    pub fn offer(&mut self, gesture: Option<Instant>, entering: bool) -> Option<Host> {
        let offer = self.access.offer(gesture, entering);
        if offer.is_some() {
            self.copying = None;
        }
        offer
    }

    pub fn suspend(&self) {
        self.access.current.store(0, Ordering::Release);
    }

    pub fn resume(&self) {
        self.access
            .current
            .store(self.access.serial, Ordering::Release);
    }

    pub fn blur(&mut self) {
        self.access.blur();
        self.access.latest.store(0, Ordering::Release);
        self.copying = None;
    }

    pub fn want(&self, serial: u32, format: Format, now: Instant) -> Result<(), Failure> {
        let until = self.access.read_until(serial, now);
        self.jobs
            .try_send(Job::Paste {
                serial,
                format,
                until,
            })
            .map_err(|_| Failure::Limit)
    }

    pub fn copied(&mut self, serial: u32, types: &[Format], recent: bool) -> Option<Host> {
        self.copying = None;
        self.access.latest.store(0, Ordering::Release);
        if !recent || self.access.current.load(Ordering::Acquire) == 0 {
            return None;
        }
        let format = if types.contains(&Format::Text) {
            Format::Text
        } else {
            *types.first()?
        };
        self.access.latest.store(serial, Ordering::Release);
        self.copying = Some(Copy {
            serial,
            format,
            bytes: vec![],
        });
        Some(Host::Want { serial, format })
    }

    pub fn data(
        &mut self,
        serial: u32,
        last: bool,
        aborted: bool,
        bytes: Vec<u8>,
    ) -> Result<(), Failure> {
        let Some(copy) = &mut self.copying else {
            return Ok(());
        };
        if copy.serial != serial {
            return Ok(());
        }
        if aborted {
            self.copying = None;
            return Ok(());
        }
        if copy.bytes.len() + bytes.len() > MAX_PASTE {
            return Err(Failure::Limit);
        }
        copy.bytes.extend(bytes);
        if last
            && let Some(copy) = self.copying.take()
            && !copy.bytes.is_empty()
        {
            self.jobs
                .try_send(Job::Copy(copy))
                .map_err(|_| Failure::Limit)?;
        }
        Ok(())
    }
}

fn paste(writer: &Writer, serial: u32, data: &[u8]) -> Result<(), Failure> {
    let mut chunks = data.chunks(128 * 1024).peekable();
    loop {
        let bytes = chunks.next().unwrap_or_default().to_vec();
        let last = chunks.peek().is_none();
        writer.send(Host::Data {
            serial,
            last,
            bytes,
        })?;
        if last {
            return Ok(());
        }
    }
}

fn board(clipboard: &mut Option<arboard::Clipboard>) -> Option<&mut arboard::Clipboard> {
    if clipboard.is_none() {
        *clipboard = arboard::Clipboard::new().ok();
    }
    clipboard.as_mut()
}

fn read(clipboard: &mut Option<arboard::Clipboard>, format: Format) -> Option<Vec<u8>> {
    let board = board(clipboard)?;
    if format == Format::Text {
        return Some(board.get_text().ok()?.into_bytes());
    }
    let image = board.get_image().ok()?;
    if image.bytes.len() > MAX_PASTE {
        return None;
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(
        &mut bytes,
        image.width.try_into().ok()?,
        image.height.try_into().ok()?,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .ok()?
        .write_image_data(&image.bytes)
        .ok()?;
    Some(bytes)
}

pub(super) fn png(bytes: &[u8]) -> Option<ImageData> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let info = decoder.read_header_info().ok()?;
    let count = (info.width as usize).checked_mul(info.height as usize)?;
    if count > MAX_PASTE / 4 {
        return None;
    }
    ImageData::from_png(bytes).ok()
}

fn write(clipboard: &mut Option<arboard::Clipboard>, copy: Copy) -> Option<()> {
    match copy.format {
        Format::Text => board(clipboard)?
            .set_text(String::from_utf8(copy.bytes).ok()?)
            .ok(),
        Format::Png => {
            let image = png(&copy.bytes)?;
            board(clipboard)?
                .set_image(arboard::ImageData {
                    width: image.width as usize,
                    height: image.height as usize,
                    bytes: image.rgba.into(),
                })
                .ok()
        }
    }
}

#[cfg(test)]
mod tests;
