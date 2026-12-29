//! A guest program worker performs one request at a time. Only its window
//! installation script carries this delimiter. Ignore other SSH input.
use super::Step;
use std::cell::RefCell;
use std::time::{Duration, Instant};

const START: &str = "<<'FC_WINDOW_BINARY'\n";
type Notify = Box<dyn FnMut(Step) + Send>;
thread_local! {
    static OBSERVER: RefCell<Option<Notify>> = const { RefCell::new(None) };
}

pub(crate) fn watch<T>(tell: impl FnMut(Step) + Send + 'static, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Notify>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.set(self.0.take());
        }
    }
    let _restore = Restore(OBSERVER.replace(Some(Box::new(tell))));
    run()
}

pub(super) struct Upload {
    start: usize,
    total: u64,
    last: Instant,
    done: u64,
    tell: Notify,
}

impl Upload {
    pub(super) fn take(script: &str) -> Option<Self> {
        if OBSERVER.with_borrow(Option::is_none) {
            return None;
        }
        let (prefix, tail) = script.split_once(START)?;
        let (encoded, _) = tail.split_once("\nFC_WINDOW_BINARY\n")?;
        let total = (encoded.trim_end_matches('=').len() * 3 / 4) as u64;
        let mut tell = OBSERVER.take()?;
        tell(Step::Downloading {
            part: 0,
            of: Some(total),
        });
        Some(Self {
            start: prefix.len() + START.len(),
            total,
            last: Instant::now(),
            done: 0,
            tell,
        })
    }

    fn bytes(&self, sent: usize) -> u64 {
        ((sent.saturating_sub(self.start) / 4 * 3) as u64).min(self.total)
    }

    pub(super) fn wrote(&mut self, sent: usize) {
        let part = self.bytes(sent);
        if part <= self.done
            || (part != self.total && self.last.elapsed() < Duration::from_millis(100))
        {
            return;
        }
        self.done = part;
        self.last = Instant::now();
        (self.tell)(Step::Downloading {
            part,
            of: Some(self.total),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn window_uploads_exclude_script_padding_and_other_guest_commands() {
        let (tx, rx) = mpsc::channel();
        let script = format!("script\n{START}QUJDREU=\nFC_WINDOW_BINARY\nchecksum");
        let offset = script.find("QUJD").unwrap();
        assert!(Upload::take(&script).is_none());
        watch(
            move |step| tx.send(step).unwrap(),
            || {
                assert!(Upload::take("other script").is_none());
                let mut transfer = Upload::take(&script).unwrap();
                assert_eq!(transfer.bytes(offset), 0);
                assert_eq!(transfer.bytes(offset + 4), 3);
                assert_eq!(transfer.bytes(offset + 8), 5);
                transfer.wrote(script.len());
                transfer.wrote(script.len());
            },
        );
        assert!(Upload::take(&script).is_none());
        assert_eq!(
            rx.into_iter().collect::<Vec<_>>(),
            [
                Step::Downloading {
                    part: 0,
                    of: Some(5)
                },
                Step::Downloading {
                    part: 5,
                    of: Some(5)
                }
            ]
        );
    }
}
