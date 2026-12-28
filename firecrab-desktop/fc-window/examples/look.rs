//! Play the computer end of a session. Arguments are the output prefix,
//! account (- for root), app command, steps, then -- and the transport command.
//! Steps: wait, popup, move=x,y, click, key=code, text=value, size=w,h, save.
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fc_wire::{Guest, Host, Limits, Rect, Size, VERSION};

struct Recording<R>(R, File);

impl<R: Read> Read for Recording<R> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(data)?;
        self.1.write_all(&data[..n])?;
        Ok(n)
    }
}

#[derive(Default)]
struct Picture {
    changes: Vec<Guest>,
    size: Size,
    bytes: Vec<u8>,
    frames: u32,
}

impl Picture {
    fn show(&mut self, w: u16, h: u16) {
        if self.size != (Size { w, h }) {
            self.size = Size { w, h };
            self.bytes = vec![0; usize::from(w) * usize::from(h) * 4];
        }
        for change in self.changes.drain(..) {
            if let Guest::Rect {
                x,
                y,
                w: width,
                bgra,
                ..
            } = change
            {
                for (row, pixels) in bgra.chunks_exact(width as usize * 4).enumerate() {
                    let start = ((y as usize + row) * w as usize + x as usize) * 4;
                    self.bytes[start..start + pixels.len()].copy_from_slice(pixels);
                }
            }
        }
        self.frames += 1;
    }

    fn save(&self, path: &str) -> io::Result<()> {
        let mut encoder =
            png::Encoder::new(File::create(path)?, self.size.w.into(), self.size.h.into());
        encoder.set_color(png::ColorType::Rgba);
        let mut bytes = self.bytes.clone();
        for pixel in bytes.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        encoder.write_header()?.write_image_data(&bytes)?;
        Ok(())
    }
}

struct Viewer {
    input: Receiver<io::Result<Guest>>,
    out: ChildStdin,
    pictures: HashMap<u32, Picture>,
    id: u32,
    popup: Option<u32>,
    scale: u32,
    size: Option<Size>,
    start: Instant,
    limits: Limits,
}

impl Viewer {
    fn send(&mut self, p: Host) -> io::Result<()> {
        p.write(&mut self.out)
    }
    fn state(&mut self) -> io::Result<()> {
        self.send(Host::State {
            id: self.id,
            size: self.size,
            active: true,
            maximized: false,
            fullscreen: false,
            asleep: false,
            scale: self.scale,
            room: Rect {
                x: -50,
                y: -50,
                w: 1600,
                h: 1000,
            },
        })
    }
    fn receive(&mut self, timeout: Duration) -> io::Result<()> {
        let p = self
            .input
            .recv_timeout(timeout)
            .map_err(|_| ErrorKind::TimedOut)??;
        self.limits.check(&p)?;
        match p {
            Guest::Window { id, frame, .. } => {
                println!("window {id} frame={frame}");
                if self.id == 0 {
                    self.id = id;
                    self.state()?;
                }
            }
            Guest::Popup {
                id,
                parent,
                x,
                y,
                w,
                h,
            } => {
                println!("popup {id} parent={parent} x={x} y={y} {w}x{h}");
                self.popup = Some(id);
            }
            Guest::Gone { id } => {
                self.pictures.remove(&id);
                if self.popup == Some(id) {
                    self.popup = None;
                }
            }
            Guest::Rect { id, .. } => self.pictures.entry(id).or_default().changes.push(p),
            Guest::Show {
                id,
                seq,
                pw,
                ph,
                w,
                h,
            } => {
                let pic = self.pictures.entry(id).or_default();
                pic.show(pw, ph);
                println!(
                    "show {id} {seq} {pw}x{ph} logical {w}x{h} at {} ms",
                    self.start.elapsed().as_millis()
                );
                self.send(Host::Seen { id, seq })?;
            }
            Guest::Ended { code, lines } => {
                println!("exit {code:?}, {} output lines", lines.len());
                return Err(ErrorKind::UnexpectedEof.into());
            }
            Guest::Field { on, secret, .. } => println!("field on={on} secret={secret}"),
            Guest::Want { serial, format } => {
                println!("paste {format:?}");
                self.send(Host::Data {
                    serial,
                    last: true,
                    bytes: "Paste test".as_bytes().into(),
                })?;
            }
            Guest::Copied { serial, types } => {
                if let Some(&format) = types.first() {
                    self.send(Host::Want { serial, format })?;
                }
            }
            Guest::Data { bytes, last, .. } => {
                println!("copied {} bytes, last={last}", bytes.len())
            }
            _ => {}
        }
        Ok(())
    }
    fn wait(&mut self, done: impl Fn(&Self) -> bool) -> io::Result<()> {
        let start = Instant::now();
        while !done(self) {
            self.receive(
                Duration::from_secs(45)
                    .checked_sub(start.elapsed())
                    .ok_or(ErrorKind::TimedOut)?,
            )?;
        }
        Ok(())
    }
    fn step(&mut self, step: &str, prefix: &str) -> io::Result<()> {
        let (name, value) = step.split_once('=').unwrap_or((step, ""));
        let pair = || value.split_once(',').ok_or(ErrorKind::InvalidInput);
        let bad = |_| ErrorKind::InvalidInput;
        match name {
            "wait" => {
                let count = self.pictures.get(&self.id).map_or(0, |p| p.frames);
                self.wait(|v| v.pictures.get(&v.id).is_some_and(|p| p.frames > count))?;
            }
            "popup" => self.wait(|v| {
                v.popup
                    .and_then(|id| v.pictures.get(&id))
                    .is_some_and(|p| p.frames > 0)
            })?,
            "settle" => {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(3) {
                    match self.receive(Duration::from_millis(180)) {
                        Err(e) if e.kind() == ErrorKind::TimedOut => break,
                        other => other?,
                    }
                }
            }
            "size" => {
                let (w, h) = pair()?;
                self.size = Some(Size {
                    w: w.parse().map_err(bad)?,
                    h: h.parse().map_err(bad)?,
                });
                self.state()?;
            }
            "scale" => {
                self.scale = value.parse().map_err(bad)?;
                self.state()?;
            }
            "move" => {
                let (x, y) = pair()?;
                self.send(Host::Move {
                    id: self.id,
                    x: x.parse().map_err(|_| ErrorKind::InvalidInput)?,
                    y: y.parse().map_err(|_| ErrorKind::InvalidInput)?,
                })?;
            }
            "click" => {
                for down in [true, false] {
                    self.send(Host::Button { button: 272, down })?;
                }
            }
            "key" => {
                for down in [true, false] {
                    self.send(Host::Key {
                        code: value.parse().map_err(bad)?,
                        down,
                    })?;
                }
            }
            "text" => self.send(Host::Commit { text: value.into() })?,
            "offer" => self.send(Host::Offer {
                types: vec![fc_wire::Format::Text],
                serial: 42,
            })?,
            "ctrl" => {
                for ctrl in [true, false] {
                    self.send(Host::Mods {
                        shift: false,
                        ctrl,
                        alt: false,
                        logo: false,
                        level3: false,
                        caps: false,
                        num: false,
                    })?;
                    if ctrl {
                        self.step(&format!("key={value}"), prefix)?;
                    }
                }
            }
            "save" => {
                for (id, pic) in &self.pictures {
                    if pic.frames > 0 {
                        pic.save(&format!("{prefix}{value}-{id}.png"))?;
                    }
                }
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
        Ok(())
    }
}

fn run() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let Some(split) = args.iter().position(|v| v == "--") else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let [prefix, user, script, steps @ ..] = &args[..split] else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let [program, rest @ ..] = &args[split + 1..] else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let start = Instant::now();
    let file = File::create(format!("{prefix}.wire"))?;
    let mut child = Command::new(program)
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().ok_or(ErrorKind::BrokenPipe)?;
    let (tx, input) = mpsc::sync_channel(10);
    let reader = std::thread::spawn(move || {
        let mut source = BufReader::new(Recording(stdout, file));
        loop {
            let p = Guest::read(&mut source);
            let end = p.is_err();
            if tx.send(p).is_err() || end {
                break;
            }
        }
    });
    let mut v = Viewer {
        input,
        out: child.stdin.take().ok_or(ErrorKind::BrokenPipe)?,
        pictures: HashMap::new(),
        id: 0,
        popup: None,
        scale: 120,
        size: None,
        start,
        limits: Limits::default(),
    };
    let result = (|| {
        let tag = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ErrorKind::Other)?
            .as_nanos();
        v.send(Host::Start {
            version: VERSION,
            dir: format!("/run/firecrab/apps/fcw1{tag}"),
            user: (user != "-").then(|| user.clone()),
            script: script.clone(),
        })?;
        v.send(Host::Screen {
            size: Size { w: 1600, h: 1000 },
            scale: v.scale,
        })?;
        for step in steps {
            v.step(step, prefix)?;
        }
        Ok(())
    })();
    drop(v);
    let _ = child.wait();
    let _ = reader.join();
    result
}

fn main() -> io::Result<()> {
    run()
}
