mod writer;
use std::io::{self, ErrorKind};
use std::time::{Duration, Instant};
pub use writer::Writer;

use fc_wire::{Host, MAX_PACKET};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::stdio::stdin;

pub fn wait(fds: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<()> {
    let timeout = timeout.and_then(|d| Timespec::try_from(d).ok());
    match poll(fds, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[derive(Default)]
pub struct Input {
    bytes: Vec<u8>,
    started: bool,
}

impl Input {
    pub fn read(&mut self) -> io::Result<Vec<Host>> {
        let mut bytes = [0; 16384];
        let n = rustix::io::read(stdin(), &mut bytes)?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.feed(&bytes[..n])
    }

    fn feed(&mut self, bytes: &[u8]) -> io::Result<Vec<Host>> {
        self.bytes.extend(bytes);
        let mut rest = &self.bytes[..];
        let mut packets = vec![];
        while let Some(header) = rest.first_chunk::<4>() {
            let len = u32::from_le_bytes(*header) as usize;
            if !(1..=MAX_PACKET).contains(&len) {
                return Err(ErrorKind::InvalidData.into());
            }
            if rest.len() < 4 + len {
                break;
            }
            let (packet, tail) = rest.split_at(len + 4);
            let mut body = packet;
            match Host::read(&mut body) {
                Ok(p) => {
                    if matches!(p, Host::Start { .. }) == self.started {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    self.started = true;
                    packets.push(p);
                }
                Err(e) if e.kind() == ErrorKind::UnexpectedEof && body.is_empty() => {}
                Err(e) => return Err(e),
            }
            rest = tail;
        }
        self.bytes.drain(..self.bytes.len() - rest.len());
        Ok(packets)
    }

    pub fn start(&mut self) -> io::Result<Vec<Host>> {
        let start = Instant::now();
        loop {
            let left = Duration::from_secs(10)
                .checked_sub(start.elapsed())
                .ok_or(ErrorKind::TimedOut)?;
            let input = stdin();
            let mut fds = [PollFd::new(&input, PollFlags::IN)];
            wait(&mut fds, Some(left))?;
            if fds[0].revents().is_empty() {
                continue;
            }
            let packets = self.read()?;
            if !packets.is_empty() {
                return Ok(packets);
            }
        }
    }
}

#[test]
fn two_start_packets_are_rejected_even_in_one_read() {
    let mut bytes = vec![];
    Host::Start {
        dir: "/run/firecrab/apps/one".into(),
        script: "true".into(),
        user: None,
        version: fc_wire::VERSION,
    }
    .write(&mut bytes)
    .unwrap();
    let mut input = Input::default();
    assert!(input.feed(&bytes[..2]).unwrap().is_empty());
    let rest = [&bytes[2..], &bytes[..]].concat();
    assert_eq!(
        input.feed(&rest).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}

#[test]
fn only_unknown_packets_can_come_before_start() {
    let mut input = Input::default();
    let mut bytes = vec![1, 0, 0, 0, 255];
    assert!(input.feed(&bytes).unwrap().is_empty());
    Host::Leave {}.write(&mut bytes).unwrap();
    assert_eq!(
        input.feed(&bytes).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}
