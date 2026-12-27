use super::mask;
use super::model::private_debug;
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const LINE: usize = 32 * 1024 * 1024;
const BUFFER: usize = 64 * 1024 * 1024;
const MARK: &[u8] = b"\x1eFC1";
const POLL: Duration = Duration::from_millis(10);

pub trait Pipe: Send + Sync {
    fn open(&self, line: &str) -> io::Result<Child>;
}

pub const SSH_OPTIONS: &[&str] = &[
    "-T",
    "-a",
    "-x",
    "-oClearAllForwardings=yes",
    "-oForwardAgent=no",
    "-oServerAliveInterval=15",
    "-oServerAliveCountMax=3",
];
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}
pub fn remote_line(folder: &str, program: &str) -> String {
    format!(
        "printf '\\036FC1\\n'; cd -- {} && exec env PATH=\"$HOME/.local/bin:$PATH\" {program}",
        quote(folder)
    )
}

#[derive(PartialEq)]
pub enum Got {
    Line(Value),
    TooLong(usize),
    NotJson,
    Ended { code: Option<i32>, why: String },
}
private_debug!(Got);

#[derive(Default)]
struct Flow {
    marked: AtomicBool,
    closed: AtomicBool,
    bytes: AtomicUsize,
}
pub struct Wire {
    monitor: Option<thread::JoinHandle<()>>,
    input: mpsc::SyncSender<Value>,
    output: mpsc::Receiver<(Got, usize)>,
    flow: Arc<Flow>,
}
impl Drop for Wire {
    fn drop(&mut self) {
        self.flow.closed.store(true, Ordering::Release);
    }
}
impl Wire {
    pub fn open(pipe: &dyn Pipe, line: &str) -> io::Result<Self> {
        Self::child(pipe.open(line)?)
    }
    pub fn child(mut child: Child) -> io::Result<Self> {
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let flow = Arc::new(Flow::default());
        let (input, rx) = mpsc::sync_channel::<Value>(256);
        let (tx, output) = mpsc::sync_channel(4000);
        let read_flow = flow.clone();
        let write_flow = flow.clone();
        let monitor = flow.clone();
        let lines = tx.clone();
        thread::spawn(move || {
            while let Ok(v) = rx.recv() {
                if write_flow.closed.load(Ordering::Acquire)
                    || serde_json::to_writer(&mut stdin, &v).is_err()
                    || stdin.write_all(b"\n").and_then(|_| stdin.flush()).is_err()
                {
                    break;
                }
            }
        });
        let reader = thread::spawn(move || read_lines(BufReader::new(stdout), &read_flow, lines));
        let errors = thread::spawn(move || error_tail(stderr));
        let monitor = thread::spawn(move || {
            let start = Instant::now();
            let mut closing = None;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break Some(s),
                    Err(_) => {
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    _ => {}
                }
                let timeout = !monitor.marked.load(Ordering::Acquire)
                    && start.elapsed() >= Duration::from_secs(20);
                if timeout
                    || (monitor.closed.load(Ordering::Acquire)
                        && closing.get_or_insert_with(Instant::now).elapsed()
                            >= Duration::from_secs(5))
                {
                    let _ = child.kill();
                    break child.wait().ok();
                }
                thread::sleep(POLL);
            };
            let _ = reader.join();
            let err = errors.join().unwrap_or_default();
            let ok = status.is_some_and(|s| s.success()) && monitor.marked.load(Ordering::Acquire);
            let why = if ok { String::new() } else { err };
            let code = if ok {
                Some(0)
            } else {
                status.and_then(|s| s.code()).filter(|c| *c != 0)
            };
            let _ = tx.send((Got::Ended { code, why }, 0));
        });
        Ok(Self {
            monitor: Some(monitor),
            input,
            output,
            flow,
        })
    }
    pub(super) fn exited(&self) -> bool {
        self.monitor
            .as_ref()
            .is_none_or(|thread| thread.is_finished())
    }
    pub fn marked(&self) -> bool {
        self.flow.marked.load(Ordering::Acquire)
    }
    pub fn send(&self, v: &Value) -> bool {
        self.input.try_send(v.clone()).is_ok()
    }
    pub fn take(&self, max: usize) -> Vec<Got> {
        self.output
            .try_iter()
            .take(max)
            .map(|(v, n)| {
                self.flow.bytes.fetch_sub(n, Ordering::Release);
                v
            })
            .collect()
    }
    pub(super) fn wait(mut self) {
        let monitor = self.monitor.take();
        self.close();
        if let Some(child) = monitor {
            let _ = child.join();
        }
    }

    pub fn close(self) {
        drop(self);
    }
}

fn read_lines(mut input: impl BufRead, flow: &Flow, out: mpsc::SyncSender<(Got, usize)>) {
    let mut data = vec![];
    let mut len = 0usize;
    while let Ok(buf) = input.fill_buf() {
        if buf.is_empty() || flow.closed.load(Ordering::Acquire) {
            break;
        }
        let newline = buf.iter().position(|b| *b == b'\n');
        let n = newline.unwrap_or(buf.len());
        len = len.saturating_add(n);
        if len <= LINE {
            data.extend_from_slice(&buf[..n]);
        }
        input.consume(n + usize::from(newline.is_some()));
        if newline.is_none() {
            continue;
        }
        if flow.marked.load(Ordering::Acquire) {
            let got = if len > LINE {
                Got::TooLong(len)
            } else {
                serde_json::from_str(&String::from_utf8_lossy(&data))
                    .map(Got::Line)
                    .unwrap_or(Got::NotJson)
            };
            let size = len.min(LINE);
            while flow.bytes.load(Ordering::Acquire) + size > BUFFER {
                if flow.closed.load(Ordering::Acquire) {
                    return;
                }
                thread::sleep(POLL);
            }
            flow.bytes.fetch_add(size, Ordering::Release);
            if out.send((got, size)).is_err() {
                return;
            }
        } else if data.strip_suffix(b"\r").unwrap_or(&data).ends_with(MARK) {
            flow.marked.store(true, Ordering::Release);
        }
        data.clear();
        len = 0;
    }
}

fn error_tail(mut stderr: impl Read) -> String {
    let mut bytes = vec![];
    let mut buf = [0; 8192];
    while let Ok(n) = stderr.read(&mut buf) {
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        let cut = bytes.len().saturating_sub(16 * 1024);
        bytes.drain(..cut);
    }
    mask(&String::from_utf8_lossy(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_fifty_megabyte_line_does_not_hide_the_next_line() {
        let mut data = b"profile\n\x1eFC1\n".to_vec();
        let n = 50 * 1024 * 1024;
        data.resize(data.len() + n, b'x');
        data.extend_from_slice(b"\n\"\xff\"\n?\n{}");
        let (send, rx) = mpsc::sync_channel(4);
        read_lines(BufReader::new(&data[..]), &Flow::default(), send);
        let lines: Vec<_> = rx.into_iter().map(|(v, _)| v).collect();
        assert_eq!(
            lines,
            [
                Got::TooLong(n),
                Got::Line(Value::String("\u{fffd}".into())),
                Got::NotJson
            ]
        );
    }
    #[test]
    fn folder_names_are_a_single_argument() {
        assert_eq!(quote("-a '$\n 한글"), "'-a '\\''$\n 한글'");
        assert!(remote_line("-x", "pwd").contains("cd -- '-x' && exec env"));
    }
    #[test]
    fn streaming_two_hundred_megabytes_only_keeps_a_tail() {
        let mut tail = super::super::Tail::default();
        let piece = "한".repeat(8192);
        for _ in 0..9000 {
            tail.push(&piece);
        }
        assert!(tail.text.len() <= 65536);
        assert_eq!(tail.cut + tail.text.len(), 9000 * piece.len());
    }
}
