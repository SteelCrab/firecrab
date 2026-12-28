use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use fc_wire::{Failure, Guest, Host, Limits, MAX_PACKET, Report, Size};
use podbag_ui::winit::event_loop::EventLoopProxy;

use super::Wake;
use super::picture::{Area, Frame, Picture};

pub(super) fn report(event: Report) {
    let _ = event.write(io::stderr().lock());
}

pub(super) enum Message {
    Control(Guest),
    Picture(Frame),
    End,
}

pub(super) struct Link {
    pub messages: mpsc::Receiver<Result<Message, Failure>>,
    pub writer: Writer,
}

impl Link {
    pub fn start(proxy: EventLoopProxy<Wake>) -> Result<Self, Failure> {
        // One finished picture in the channel and one at send(). Do not even
        // read the next rectangle until the event loop has picked one up.
        let (send, messages) = mpsc::sync_channel(1);
        let reader = proxy.clone();
        thread::Builder::new()
            .name("pictures".into())
            .spawn(move || {
                let mut stream = Stream::default();
                let mut input = BufReader::new(io::stdin().lock());
                loop {
                    let next = stream.read(&mut input);
                    let last = matches!(
                        next,
                        Err(_) | Ok(Message::End | Message::Control(Guest::Ended { .. }))
                    );
                    if send.send(next).is_err() || reader.send_event(Wake::Read).is_err() || last {
                        break;
                    }
                }
            })
            .map_err(|_| Failure::NoAnswer)?;
        let writer = Writer::default();
        let out = writer.clone();
        thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                if out.write(io::stdout().lock()).is_err() {
                    let _ = proxy.send_event(Wake::Closed);
                }
            })
            .map_err(|_| Failure::NoAnswer)?;
        Ok(Self { messages, writer })
    }
}

fn failure(error: io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::FileTooLarge => Failure::Limit,
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => Failure::Broken,
        _ => Failure::NoAnswer,
    }
}

#[derive(Default)]
pub(super) struct Stream {
    hello: bool,
    limits: Limits,
    pictures: HashMap<u32, Picture>,
}

impl Stream {
    pub fn read(&mut self, from: &mut impl BufRead) -> Result<Message, Failure> {
        loop {
            // A clean EOF leaves the front free to report the ssh exit status.
            if from.fill_buf().map_err(failure)?.is_empty() {
                return Ok(Message::End);
            }
            let packet = Guest::read(&mut *from).map_err(failure)?;
            if matches!(packet, Guest::Hello { .. }) == self.hello {
                return Err(Failure::Broken);
            }
            self.hello = true;
            self.limits.check(&packet).map_err(failure)?;
            match packet {
                Guest::Rect {
                    id,
                    x,
                    y,
                    w,
                    h,
                    bgra,
                } => {
                    self.pictures
                        .entry(id)
                        .or_default()
                        .write(Area { x, y, w, h }, &bgra);
                }
                Guest::Show {
                    id,
                    seq,
                    pw,
                    ph,
                    w,
                    h,
                } => {
                    let frame = self.pictures.entry(id).or_default().finish(
                        id,
                        seq,
                        Size { w: pw, h: ph },
                        Size { w, h },
                    );
                    return Ok(Message::Picture(frame));
                }
                Guest::Gone { id } => {
                    self.pictures.remove(&id);
                    return Ok(Message::Control(packet));
                }
                _ => return Ok(Message::Control(packet)),
            }
        }
    }
}

const STALL: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Queue {
    items: VecDeque<(Option<u32>, Vec<u8>)>,
    bytes: usize,
    closed: bool,
}

impl Queue {
    fn replaces(&self, motion: Option<u32>) -> bool {
        motion.is_some() && self.items.back().is_some_and(|(id, _)| *id == motion)
    }

    fn push(&mut self, motion: Option<u32>, data: Vec<u8>) {
        if self.replaces(motion)
            && let Some((_, old)) = self.items.pop_back()
        {
            self.bytes -= old.len();
        }
        self.bytes += data.len();
        self.items.push_back((motion, data));
    }
}

#[derive(Clone, Default)]
pub(super) struct Writer(Arc<(Mutex<Queue>, Condvar)>);

impl Writer {
    pub fn send(&self, packet: Host) -> Result<(), Failure> {
        self.enqueue(packet, STALL)
    }

    fn enqueue(&self, packet: Host, wait: Duration) -> Result<(), Failure> {
        let mut data = Vec::new();
        packet.write(&mut data).map_err(failure)?;
        let motion = match packet {
            Host::Move { id, .. } => Some(id),
            _ => None,
        };
        // Pasting cannot take the space reserved for keys, clicks and SEEN.
        let limit = if matches!(packet, Host::Data { .. }) {
            MAX_PACKET / 2
        } else {
            MAX_PACKET
        };
        let (lock, changed) = &*self.0;
        let queue = lock.lock().map_err(|_| Failure::NoAnswer)?;
        // MOVE is a fixed-size packet. Replacing the tail never grows the queue.
        let full = |q: &Queue| q.bytes + data.len() > limit && !q.replaces(motion);
        let (mut queue, _) = changed
            .wait_timeout_while(queue, wait, |q| !q.closed && full(q))
            .map_err(|_| Failure::NoAnswer)?;
        if queue.closed || full(&queue) {
            return Err(Failure::NoAnswer);
        }
        queue.push(motion, data);
        changed.notify_all();
        Ok(())
    }

    fn write(&self, mut to: impl Write) -> io::Result<()> {
        let (lock, changed) = &*self.0;
        loop {
            let queue = lock.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
            let mut queue = changed
                .wait_while(queue, |q| q.items.is_empty() && !q.closed)
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
            let Some((_, bytes)) = queue.items.pop_front() else {
                return Ok(());
            };
            queue.bytes -= bytes.len();
            changed.notify_all();
            drop(queue);
            if let Err(error) = to.write_all(&bytes).and_then(|()| to.flush()) {
                self.close();
                return Err(error);
            }
        }
    }

    fn close(&self) {
        let (lock, changed) = &*self.0;
        if let Ok(mut queue) = lock.lock() {
            queue.closed = true;
            changed.notify_all();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.writer.close();
    }
}

#[cfg(test)]
mod tests;
