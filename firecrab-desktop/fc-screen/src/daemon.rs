use crate::{
    SOCK, mcp,
    server::{Screen, Server},
    wire::Packet,
};
use std::fs;
use std::io;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};
enum Message {
    Add(u64, SyncSender<Packet>),
    Read(u64, Packet),
    End(u64),
}

fn client(id: u64, mut socket: UnixStream, events: SyncSender<Message>) -> io::Result<()> {
    let mut output = socket.try_clone()?;
    output.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (tx, rx) = mpsc::sync_channel::<Packet>(64);
    if events.send(Message::Add(id, tx)).is_err() {
        return Ok(());
    }
    thread::spawn(move || {
        for message in rx {
            if message.write(&mut output).is_err() {
                break;
            }
        }
        let _ = output.shutdown(std::net::Shutdown::Both);
    });
    while let Ok(packet) = Packet::read(&mut socket, mcp::REQUEST) {
        if events.send(Message::Read(id, packet)).is_err() {
            break;
        }
    }
    let _ = events.send(Message::End(id));
    Ok(())
}

fn root_peer(socket: &UnixStream) -> bool {
    rustix::net::sockopt::socket_peercred(socket).is_ok_and(|c| c.uid.is_root())
}

pub fn listen(screen: impl Screen, policies: bool) -> io::Result<()> {
    let _ = fs::remove_file(SOCK);
    let listener = UnixListener::bind(SOCK)?;
    let (send, recv) = mpsc::sync_channel(256);
    thread::spawn(move || {
        for (id, stream) in listener.incoming().enumerate() {
            let Ok(stream) = stream else {
                break;
            };
            if !root_peer(&stream) {
                continue;
            }
            let events = send.clone();
            thread::spawn(move || {
                let _ = client(id as u64, stream, events);
            });
        }
    });
    let mut server = Server::new(screen, Instant::now());
    server.policies = policies;
    loop {
        if crate::session::stopping() {
            return Ok(());
        }
        let first = recv.recv_timeout(server.delay());
        if matches!(first, Err(mpsc::RecvTimeoutError::Disconnected)) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        for msg in first.into_iter().chain(recv.try_iter().take(63)) {
            let now = Instant::now();
            match msg {
                Message::Add(id, reply) => server.add(id, reply),
                Message::Read(id, p) => {
                    server.receive(id, p, now)?;
                    if server.retire {
                        // Do not exit until the installer has read its reply.
                        let deadline = Instant::now() + Duration::from_secs(3);
                        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                            match recv.recv_timeout(left) {
                                Ok(Message::End(done)) if done == id => break,
                                Err(_) => break,
                                _ => {}
                            }
                        }
                        return Ok(());
                    }
                }
                Message::End(id) => server.remove(id, now)?,
            }
        }
        server.tick(Instant::now())?;
    }
}

#[cfg(test)]
#[test]
fn a_socket_pair_has_the_rights_of_its_creator() {
    let (sender, receiver) = UnixStream::pair().unwrap();
    assert_eq!(root_peer(&receiver), rustix::process::geteuid().is_root());
    drop(sender);
}
