mod launch;
mod transport;

use std::io::{self, ErrorKind, Write};
use std::sync::Arc;
use std::time::Duration;

use fc_wire::{Guest, Host, VERSION};
use rustix::event::{PollFd, PollFlags};
use rustix::process::{PidfdFlags, pidfd_open};
use rustix::stdio::stdin;
use wayland_server::Display;

use fc_window::Server;
use launch::App;
use transport::{Input, Writer, wait};

fn main() -> std::process::ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some("check".as_ref()) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fc-window {:?}", e.kind());
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    Guest::Hello { version: VERSION }.write(io::stdout())?;
    io::stdout().flush()?;
    let mut input = Input::default();
    let mut initial = input.start()?.into_iter();
    let Some(Host::Start {
        dir, script, user, ..
    }) = initial.next()
    else {
        return Err(ErrorKind::InvalidData.into());
    };
    let mut app = App::start(&dir, &script, user.as_deref())?;
    let mut writer = Writer::start()?;
    let mut display = Display::<Server>::new().map_err(|_| ErrorKind::Other)?;
    let mut handle = display.handle();
    let mut server = Server::new(&handle);
    for p in initial {
        server.input(p);
    }
    let pid = pidfd_open(app.pid()?, PidfdFlags::empty()).ok();
    let mut logging = true;
    loop {
        let mut delay = None;
        if !writer.busy {
            delay = server.tick();
            writer.send(server.drain().collect())?;
        }
        display.flush_clients()?;
        let input_fd = stdin();
        let mut fds = vec![
            PollFd::new(&input_fd, PollFlags::IN),
            PollFd::new(&app.socket, PollFlags::IN),
            PollFd::new(&display, PollFlags::IN),
            PollFd::new(&writer.wake, PollFlags::IN),
        ];
        if let Some(fd) = &pid {
            fds.push(PollFd::new(fd, PollFlags::IN));
        }
        if logging {
            fds.push(PollFd::new(&app.output, PollFlags::IN));
        }
        if pid.is_none() {
            delay = Some(delay.map_or(Duration::from_millis(100), |d| {
                d.min(Duration::from_millis(100))
            }));
        }
        let lines_index = fds.len() - 1;
        if !writer.busy {
            server.transfer_fds(&mut fds);
        }
        wait(&mut fds, delay)?;
        let ready = |i: usize| !fds[i].revents().is_empty();
        let connect = ready(1);
        let clients = ready(2);
        let lines = logging && ready(lines_index);
        let readable = ready(0);
        if ready(3) {
            writer.ready()?;
        }
        if readable {
            for p in input.read()? {
                server.input(p);
            }
        }
        if connect {
            let (stream, _) = app.socket.accept()?;
            handle.insert_client(stream, Arc::new(()))?;
        }
        if clients {
            display.dispatch_clients(&mut server)?;
            display.flush_clients()?;
        }
        if lines {
            logging = app.collect()?;
        }
        if app.child.try_wait()?.is_some() {
            return writer.finish(app.ended()?);
        }
    }
}
