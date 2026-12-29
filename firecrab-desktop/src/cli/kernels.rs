use super::*;
use crate::session::kernels::{Change, Event, List};
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};

fn list(result: Output, words: Words) -> Result<List, String> {
    if let Ok(list) = serde_json::from_str::<List>(&result.out)
        && (result.ok || list.auto_update.is_none())
    {
        return Ok(list);
    }
    if result.code == Some(2) && result.err.contains("kernel") {
        return Ok(List {
            old_command: true,
            ..List::default()
        });
    }
    Err(words.t("kernels.failed").into())
}

impl Cli {
    pub(super) fn read_kernels(&self) -> Result<List, String> {
        let words = self.words();
        list(
            run(
                words,
                &self.path()?,
                &["kernel", "list", "--json"],
                Some(READ_LIMIT),
            )?,
            words,
        )
    }

    pub(super) fn run_kernel(
        &self,
        change: &Change,
        stop: &Stop,
        send: &mut dyn FnMut(Event),
    ) -> Result<(), String> {
        let path = self.path()?;
        let words = self.words();
        let error = || words.t("kernels.failed").to_owned();
        let mut args = vec!["kernel"];
        let values = match change {
            Change::Auto(_) => &[][..],
            Change::Remove(versions) => versions.as_slice(),
            Change::Update { ids, version, .. } => {
                if !valid_name(version) {
                    return Err(error());
                }
                ids.as_slice()
            }
        };
        if values.iter().any(|value| !valid_name(value)) {
            return Err(error());
        }
        match change {
            Change::Auto(on) => args.extend(["auto", if *on { "on" } else { "off" }]),
            Change::Remove(versions) => {
                args.push("delete");
                args.extend(versions.iter().map(String::as_str));
            }
            Change::Update {
                ids,
                version,
                restart,
            } => {
                args.extend(["update", "--json", "--version", version]);
                if *restart {
                    args.push("--restart");
                }
                args.extend(ids.iter().map(String::as_str));
            }
        }
        if !matches!(change, Change::Update { .. }) {
            return run(words, &path, &args, None)?
                .ok
                .then_some(())
                .ok_or_else(error);
        }
        let mut command = piped(&path, &args);
        #[cfg(windows)]
        command
            .stdin(Stdio::piped())
            .env("FIRECRAB_KERNEL_CANCEL_STDIN", "1");
        let mut child = command.spawn().map_err(|_| error())?;
        let err = child.stderr.take().map(drain);
        let (tx, rx) = sync_channel(16);
        let stdout = child.stdout.take();
        let reader = thread::spawn(move || {
            if let Some(out) = stdout {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Ok(event) = serde_json::from_str::<Event>(&line)
                        && tx.send(event).is_err()
                    {
                        break;
                    }
                }
            }
        });
        let mut downloading = false;
        let mut cancelled = false;
        let mut finished = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(event) => {
                    downloading = event.downloading();
                    finished = matches!(
                        event,
                        Event::Done { .. } | Event::Back { .. } | Event::Failed { .. }
                    );
                    send(event);
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !cancelled && downloading && stop.asked() {
                cancelled = true;
                // A hard kill can strand a restart or leave our download running.
                #[cfg(unix)]
                {
                    use rustix::process::{Pid, Signal, kill_process};
                    let _ = kill_process(Pid::from_child(&child), Signal::INT);
                }
                #[cfg(windows)]
                if let Some(mut input) = child.stdin.take() {
                    use std::io::Write;
                    let _ = input.write_all(b"cancel\n");
                }
            }
        }
        let status = child.wait();
        let _ = reader.join();
        if let Some(reader) = err {
            let _ = reader.join();
        }
        (finished && status.is_ok_and(|s| s.success()))
            .then_some(())
            .ok_or_else(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_service_keeps_its_rows_despite_the_nonzero_exit() {
        let read = |out: &str, code| {
            list(
                Output {
                    ok: false,
                    code: Some(code),
                    out: out.into(),
                    err: "kernel".into(),
                },
                Words::EN,
            )
        };
        let old = read(
            r#"{"kernels":[{"version":"7.4","installed":true}],"autoUpdate":null}"#,
            1,
        )
        .unwrap();
        assert_eq!(old.kernels.len(), 1);
        assert_eq!(old.auto_update, None);
        let missing = read("", 2).unwrap();
        use crate::session::{Jobs, Session, kernels::Reply};
        let mut s = Session::new(
            std::sync::Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words::EN,
        );
        let _ = s.apply(Reply::List(0, Ok(old)).into());
        assert_eq!(s.kernel_page().notice, Some(Words::EN.t("kernels.old")));
        let _ = s.apply(Reply::List(0, Ok(missing)).into());
        assert!(s.kernel_page().notice.unwrap().contains("command"));
        assert!(read("", 1).is_err());
    }
}
