use super::*;
use std::sync::mpsc::{Receiver, TryRecvError};

pub(in crate::ai) fn preview(
    host: Arc<dyn Host>,
    vm: String,
    p: Provider,
    model: String,
    tx: Sender<Msg>,
) -> Running {
    let (cancel, stop) = std::sync::mpsc::channel();
    let thread = thread::spawn(move || {
        // A failed preview must leave the last usable list intact.
        let _ = read(host.as_ref(), &vm, p, &tx, &stop, Some(model));
    });
    Running {
        _cancel: cancel,
        input: None,
        thread,
    }
}

pub(super) fn read(
    host: &dyn Host,
    vm: &str,
    p: Provider,
    tx: &Sender<Msg>,
    stop: &Receiver<()>,
    mut preview: Option<String>,
) -> Result<(), String> {
    if !matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
        return Ok(());
    }
    let tunnel = local::tunnel(host, vm, p).map_err(|_| String::new())?;
    let command = account::agent(p, tunnel.as_ref().map(|t| t.config.clone()), true);
    let wire = host
        .open_tunnel(
            vm,
            &remote_line("/root", &command),
            tunnel.as_ref().map(|t| t.argument.as_str()),
        )
        .and_then(Wire::child)
        .map_err(|_| String::new())?;
    let start = Instant::now();
    let mut driver = None;
    let mut models = vec![];
    let mut closing = None;
    while start.elapsed() < Duration::from_secs(180) {
        if !matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
            return Ok(());
        }
        for got in wire.take(64) {
            let v = match got {
                Got::Line(v) => v,
                Got::Ended { .. } => return Err(String::new()),
                _ => continue,
            };
            if closing.is_some() {
                if v["id"] == 9001 || v["id"] == 9002 {
                    if v["id"] == 9001
                        && let Some(session) = closing.take()
                    {
                        wire.send(&json!({"jsonrpc":"2.0","id":9002,"method":"session/close","params":{"sessionId":session}}));
                        closing = Some(String::new());
                        continue;
                    }
                    let _ = tx.send(Msg::Models {
                        vm: vm.into(),
                        provider: p,
                        models,
                    });
                    wire.wait();
                    return Ok(());
                }
                continue;
            }
            if driver.is_none()
                && let Some(folder) = v["folder"].as_str().filter(|s| s.starts_with('/'))
            {
                let mut rights = Rights::default();
                rights[Reach::Screen] = Rule::Block;
                driver = Some(acp::Acp::new(p, rights, folder, None));
                wire.send(&acp::initialize());
                continue;
            }
            let Some(d) = &mut driver else { continue };
            let out = d.line(&v);
            for send in out.send {
                if !wire.send(&send) {
                    return Err(String::new());
                }
            }
            for event in out.events {
                match event {
                    Event::Models(rows) => models = rows,
                    Event::Ready {
                        session: Some(id), ..
                    } => {
                        if let Some(model) = preview.take()
                            && let Some(out) = d.preview(&model)
                        {
                            for message in out.send {
                                if !wire.send(&message) {
                                    return Err(String::new());
                                }
                            }
                            continue;
                        }
                        let (seq, method) = if d.delete {
                            (9001, "session/delete")
                        } else {
                            (9002, "session/close")
                        };
                        wire.send(&json!({"jsonrpc":"2.0","id":seq,"method":method,"params":{"sessionId":id}}));
                        closing = Some(id);
                    }
                    Event::End(_) => return Err(String::new()),
                    _ => {}
                }
            }
        }
        if let Some(out) = driver.as_mut().and_then(|d| d.retry(Instant::now())) {
            for message in out.send {
                if !wire.send(&message) {
                    return Err(String::new());
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(String::new())
}

#[cfg(test)]
#[test]
fn cancelling_before_the_read_starts_does_not_open_the_guest_or_report_failure() {
    struct NoGuest;
    impl Host for NoGuest {
        fn open(&self, _: &str, _: &str) -> std::io::Result<std::process::Child> {
            panic!("cancelled read opened the guest")
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            unreachable!()
        }
        fn save_rights(&self, _: &str, _: Rights) {
            unreachable!()
        }
    }
    let (cancel, stop) = std::sync::mpsc::channel();
    let (tx, replies) = std::sync::mpsc::channel();
    drop(cancel);
    assert!(read(&NoGuest, "dev", Provider::Grok, &tx, &stop, None).is_ok());
    assert!(replies.try_recv().is_err());
}
