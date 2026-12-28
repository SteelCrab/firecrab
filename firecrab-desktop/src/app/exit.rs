use super::{Desktop, Jobs, Msg, WindowEvent};

impl Drop for Desktop {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl Desktop {
    pub(super) fn close_windows(&mut self) -> bool {
        if self.waiting_for_windows {
            return false;
        }
        let allow = self.session.updates.before_quit();
        if !self.session.sample
            && let Jobs::Threads { send, .. } = &self.session.jobs
        {
            self.waiting_for_windows = true;
            let send = send.clone();
            std::thread::spawn(move || {
                let closed =
                    crate::guest::apps::quit_windows(std::time::Duration::from_secs(5), allow);
                send(Msg::Window(WindowEvent::WindowsClosed(closed)));
            });
            return false;
        }
        self.answer_quit(allow())
    }

    pub(super) fn answer_quit(&mut self, yes: bool) -> bool {
        self.waiting_for_windows = false;
        self.session.updates.close = false;
        if yes {
            self.cleanup();
            if !self.session.sample {
                crate::guest::access::end_all_forwards();
                crate::terminals::end_all();
            }
        }
        #[cfg(target_os = "macos")]
        crate::macos::reply_to_quit(yes);
        yes
    }

    fn cleanup(&mut self) {
        if std::mem::replace(&mut self.cleaned_up, true) {
            return;
        }
        if let Some(desk) = &mut self.session.ai {
            for id in desk.quit() {
                desk.stop(&id);
            }
        }
        self.session
            .shutdown_handle()
            .shutdown_with(self.browser.get());
        self.session.terminals.close_all();
    }
}

#[cfg(unix)]
impl Desktop {
    pub fn listen_for_exit(&self) -> std::io::Result<()> {
        use signal_hook::iterator::Signals;

        let mut signals = Signals::new(crate::session::exit_signals()?)?;
        let window = self.session.shutdown_handle();
        let browser = self.browser.clone();
        std::thread::spawn(move || {
            for signal in signals.forever() {
                if !crate::guest::apps::quit_windows(std::time::Duration::from_secs(5), || true) {
                    continue;
                }
                window.shutdown_with(browser.get());
                crate::guest::access::end_all_forwards();
                crate::terminals::end_all();
                std::process::exit(128 + signal);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Desktop, Jobs, Msg, Session};
    use crate::commands::{Exit, Form};
    use crate::host::Host;
    use crate::mock::Mock;
    use crate::session::Reply;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::channel;

    fn busy_window() -> (Desktop, Session, std::sync::mpsc::Receiver<()>) {
        let mock = Arc::new(Mock::sample());
        mock.hold.store(true, Ordering::Release);
        let (sent, replies) = channel();
        let jobs = || {
            let sent = sent.clone();
            Jobs::Threads {
                refresh: channel().0,
                send: Arc::new(move |msg| {
                    if let Msg::Commands(reply) = msg
                        && let Reply::Ended(_, end) = *reply
                        && end.exit == Exit::Stopped
                    {
                        eprintln!("stopped command");
                        let _ = sent.send(());
                    }
                }),
            }
        };
        let mut window = Desktop::new(mock.clone(), jobs(), crate::words::Words::EN);
        let mut web = Session::new(mock.clone(), jobs(), window.words);
        let _ = window.browser.set(web.shutdown_handle());
        let catalog = mock.catalog().unwrap();
        let form = Form::new(catalog.command("vm list").unwrap());
        window.session.run(form.line());
        web.run(form.line());
        (window, web, replies)
    }

    #[test]
    fn cleanup_is_complete_before_the_quit_answer_even_while_the_loop_is_alive() {
        use podbag_ui::testing::Harness;
        use podbag_ui::ui::UiView;
        let (window, _web, replies) = busy_window();
        let mut h = Harness::new(UiView::new(window), 900., 700.);
        h.message(Msg::Menu(super::super::MenuChoice::Quit));
        if !h.quit_requested() {
            h.click_id(podbag_ui::Id::of("confirm"));
        }
        assert!(h.quit_requested());
        assert_eq!(replies.try_iter().count(), 2);
    }

    #[test]
    fn quitting_the_window_waits_for_its_own_and_the_browsers_commands() {
        let (window, _web, replies) = busy_window();
        drop(window);
        assert_eq!(replies.try_iter().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn quitting_the_window_ends_the_terminals_the_browser_shows_too() {
        use crate::guest::shell::Place;
        use crate::terminals::{Kind, Size};

        let mut window = Desktop::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            crate::words::Words::EN,
        );
        window.set_terminals(crate::mock::terminals("exec cat"));
        let browser = window.session.terminals.share(Arc::new(|| {}));
        let vm = Place {
            id: "vm-1".into(),
            on: true,
            ..Place::default()
        };
        let size = Size { rows: 24, cols: 80 };
        window
            .session
            .terminals
            .open(&vm, Kind::Shell, size)
            .unwrap();
        drop(window);
        assert_eq!(browser.count(&vm.id), 0);
    }

    #[test]
    #[cfg(unix)]
    fn a_signal_waits_for_both_sessions_before_exit() {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

        const KEY: &str = "FIRECRAB_WINDOW_TEST_SIGNAL";
        for signal in [SIGHUP, SIGINT, SIGTERM] {
            if std::env::var(KEY).ok() == Some(signal.to_string()) {
                let nohup = signal == SIGTERM;
                let action = if nohup { libc::SIG_IGN } else { libc::SIG_DFL };
                // SAFETY: Both dispositions install no callback. Only this child changes them.
                unsafe { libc::signal(SIGHUP, action) };
                let (window, _web, _replies) = busy_window();
                window.listen_for_exit().unwrap();
                if nohup {
                    signal_hook::low_level::raise(SIGHUP).unwrap();
                }
                signal_hook::low_level::raise(signal).unwrap();
                std::thread::sleep(std::time::Duration::from_secs(10));
                panic!("the process did not exit");
            }
        }
        for signal in [SIGHUP, SIGINT, SIGTERM] {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "a_signal_waits_for_both_sessions_before_exit",
                    "--nocapture",
                ])
                .env(KEY, signal.to_string())
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(128 + signal));
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(stderr.matches("stopped command").count(), 2);
        }
    }
}
