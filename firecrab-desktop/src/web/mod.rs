//! Firecrab in a browser of this computer.

mod access;
mod actions;
mod chat;
mod commands;
mod film;
mod http;
mod icon;
mod images;
mod inside;
mod interrupt;
mod navigation;
mod page;
mod scene;
mod screen;
mod ssh;
mod state;
mod terminal;
mod text;

use std::io::{self, IsTerminal};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};

use crate::host::Host;
use crate::session::{self, Jobs};
use crate::settings::Store;
use crate::words::Words;

use access::Access;
use state::State;

/// Serves the app to browsers of this computer, as long as it lives.
pub struct Server {
    origin: String,
    words: Words,
    access: Arc<Mutex<Access>>,
    stop: Arc<AtomicBool>,
    serve: Option<JoinHandle<()>>,
    state: Arc<Mutex<State>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Server {
    /// Listens on 127.0.0.1 only. `port` 0: a free one.
    pub fn start(
        host: Arc<dyn Host>,
        store: Store,
        words: Words,
        port: u16,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| {
            let port = port.to_string();
            if error.kind() == io::ErrorKind::AddrInUse {
                words.fill("web.port_used", &[("port", &port)])
            } else {
                words.fill(
                    "web.port_failed",
                    &[("port", &port), ("reason", &error.to_string())],
                )
            }
        })?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let access = Arc::new(Mutex::new(Access::new(words)?));
        let stop = Arc::new(AtomicBool::new(false));
        let (refresh, asked) = mpsc::channel();
        // The callbacks must not keep the session or its refresh sender alive.
        let state = Arc::new_cyclic(|weak: &std::sync::Weak<Mutex<State>>| {
            let weak = weak.clone();
            let jobs = Jobs::Threads {
                refresh,
                send: Arc::new(move |msg| {
                    // A terminal's reader must never wait for the state: its pages have their own bell.
                    if matches!(msg, session::Msg::Terminals) {
                        return;
                    }
                    if let Some(state) = weak.upgrade() {
                        lock(&state).hear(msg);
                    }
                }),
            };
            Mutex::new(State::new(host.clone(), jobs, store, words))
        });
        {
            let chats = Arc::downgrade(&state);
            thread::spawn(move || {
                while let Some(state) = chats.upgrade() {
                    lock(&state).chat_frame();
                    drop(state);
                    thread::sleep(std::time::Duration::from_millis(32));
                }
            });
        }
        let watching = Arc::downgrade(&state);
        thread::spawn(move || {
            session::watch(&*host, &asked, |msg| {
                let Some(state) = watching.upgrade() else {
                    return false;
                };
                lock(&state).hear(msg);
                true
            });
        });
        let app = http::App::new(addr.port(), words, access.clone(), state.clone());
        let stopping = stop.clone();
        let serve = thread::spawn(move || http::serve(listener, app, stopping));
        Ok(Self {
            origin: format!("http://{addr}"),
            words,
            access,
            stop,
            serve: Some(serve),
            state,
        })
    }

    /// Terminals for tests and pictures, which bring their own sandbox.
    #[doc(hidden)]
    pub fn set_terminals(&self, terminals: crate::terminals::Terminals) {
        lock(&self.state).session.terminals = terminals;
    }

    /// A sign-in in a terminal, as the AI accounts page asks for it.
    #[doc(hidden)]
    pub fn sign_in(&self, vm: &str, provider: crate::ai::Provider) -> bool {
        let mut state = lock(&self.state);
        let done = state.terminal_sign_in(vm, provider);
        state.publish();
        done
    }

    /// An address that opens the app once. Each call makes a new one.
    pub fn address(&self) -> String {
        let key = lock(&self.access).issue();
        format!("{}/#{key}", self.origin)
    }

    /// Opens a new address in the browser that the user chose.
    pub fn open(&self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let opened = objc2::rc::autoreleasepool(|_| {
            use objc2_app_kit::NSWorkspace;
            use objc2_foundation::{NSString, NSURL};

            let address = NSString::from_str(&self.address());
            NSURL::URLWithString(&address)
                .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
        });
        #[cfg(not(target_os = "macos"))]
        let opened = open::that_detached(self.address()).is_ok();

        // Launcher errors can contain the complete address.
        if opened {
            return Ok(());
        }
        Err(self.words.t("web.open_failed").into())
    }

    pub fn set_film_accounts(&self, accounts: crate::scene::Accounts) {
        let mut state = lock(&self.state);
        if state.film_accounts != accounts {
            state.film_accounts = accounts;
            state.publish();
        }
    }

    /// Take the handle before waiting. A command can need the state lock to finish.
    pub(crate) fn shutdown_handle(&self) -> session::Shutdown {
        lock(&self.state).session.shutdown_handle()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.serve.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
        self.shutdown_handle().shutdown();
    }
}

/// `firecrab-ui --web`: serves until the process ends.
pub fn run(
    host: Arc<dyn Host>,
    store: Store,
    words: Words,
    port: u16,
    open: bool,
) -> Result<(), String> {
    let interrupt = interrupt::Interrupt::listen().map_err(|e| e.to_string())?;
    let server = Server::start(host, store, words, port)?;
    // A background terminal read should fail instead of suspending the server.
    #[cfg(unix)]
    // SAFETY: SIGTTIN accepts SIG_IGN, which installs no callback.
    unsafe {
        libc::signal(libc::SIGTTIN, libc::SIG_IGN);
    }
    let (send, enter) = mpsc::channel();
    let reader = send.clone();
    thread::spawn(move || read_input(reader));
    let mut open = open;
    loop {
        open = open && server.open().is_ok();
        if open {
            let message = words.t("web.opened");
            println!("{message} {}", server.origin);
        } else {
            println!("{}", server.address());
        }
        println!("{}", words.t("web.keys"));
        loop {
            let pressed = enter
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_ok();
            #[cfg(unix)]
            if interrupt.exiting() {
                crate::guest::access::end_all_forwards();
                return Ok(());
            }
            let mut state = lock(&server.state);
            if state.quit {
                return Ok(());
            }
            if interrupt.take() {
                if state.quitting.is_some() || state.session.unfinished().is_none() {
                    crate::guest::access::end_all_forwards();
                    return Ok(());
                }
                let message = state.ask_quit();
                println!("\n{message}\n{}", state.session.words.t("web.quit_keys"));
            } else if pressed {
                if state.quitting.take().is_none() {
                    break;
                }
                state.publish();
            }
        }
    }
}

fn read_input(enter: mpsc::Sender<()>) {
    let input = io::stdin();
    while input.is_terminal() {
        match input.read_line(&mut String::new()) {
            Ok(n) if n > 0 => {
                if enter.send(()).is_err() {
                    break;
                }
            }
            #[cfg(unix)]
            Err(e) if e.raw_os_error() == Some(libc::EIO) => {
                thread::sleep(std::time::Duration::from_millis(500));
            }
            _ => break,
        }
    }
}
