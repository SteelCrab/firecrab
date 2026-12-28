use std::fs::File;
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Duration;

use fc_wire::Guest;
use rustix::io::fcntl_dupfd_cloexec;
use rustix::stdio::stdout;

pub struct Writer {
    tx: SyncSender<Vec<Guest>>,
    pub wake: UnixStream,
    pub busy: bool,
    done: mpsc::Receiver<io::Result<()>>,
}

impl Writer {
    pub fn start() -> io::Result<Self> {
        let output = File::from(fcntl_dupfd_cloexec(stdout(), 3)?);
        Self::with_output(output)
    }

    fn with_output(output: impl Write + Send + 'static) -> io::Result<Self> {
        // One batch in flight plus a reserved slot for ENDED. Never block
        // the thread that watches for stdin closing behind a full stdout.
        let (tx, rx) = mpsc::sync_channel::<Vec<Guest>>(2);
        let (wake, mut ready) = UnixStream::pair()?;
        let (finished, done) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            let mut to = BufWriter::with_capacity(64 * 1024, output);
            let result = (|| {
                for batch in rx {
                    for p in batch {
                        p.write(&mut to)?;
                    }
                    to.flush()?;
                    ready.write_all(&[1])?;
                }
                Ok(())
            })();
            let _ = finished.send(result);
        })?;
        Ok(Self {
            tx,
            wake,
            busy: false,
            done,
        })
    }

    pub fn send(&mut self, packets: Vec<Guest>) -> io::Result<()> {
        if !packets.is_empty() {
            self.tx
                .try_send(packets)
                .map_err(|_| ErrorKind::BrokenPipe)?;
            self.busy = true;
        }
        Ok(())
    }

    pub fn ready(&mut self) -> io::Result<()> {
        self.wake.read_exact(&mut [0])?;
        self.busy = false;
        Ok(())
    }

    pub fn finish(mut self, ended: Guest) -> io::Result<()> {
        self.send(vec![ended])?;
        drop(self.tx);
        self.done
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| ErrorKind::BrokenPipe)?
    }
}

#[test]
fn ended_follows_the_last_picture_even_if_it_is_still_in_flight() {
    let (mut input, out) = UnixStream::pair().unwrap();
    let mut writer = Writer::with_output(out).unwrap();
    let show = Guest::Show {
        id: 1,
        seq: 2,
        pw: 4,
        ph: 4,
        w: 4,
        h: 4,
    };
    let end = Guest::Ended {
        code: Some(0),
        lines: vec![],
    };
    writer.send(vec![show.clone()]).unwrap();
    writer.finish(end.clone()).unwrap();
    assert_eq!(Guest::read(&mut input).unwrap(), show);
    assert_eq!(Guest::read(&mut input).unwrap(), end);
}
