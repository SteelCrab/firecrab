use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use crate::session::{Jobs, Msg};

use super::Store;
use super::file::Pending;

pub(super) struct Writer {
    pub send: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    fn new(file: PathBuf, pending: Arc<Pending>, notify: Arc<dyn Fn(Msg) + Send + Sync>) -> Self {
        let (send, requests) = mpsc::channel();
        let thread = thread::spawn(move || {
            for () in requests {
                if pending.save(&file).is_err() {
                    notify(Msg::SaveFailed);
                }
            }
        });
        Self {
            send: Some(send),
            thread: Some(thread),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.send.take();
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl Store {
    pub(crate) fn for_jobs(mut self, jobs: &Jobs) -> Self {
        if let (Some(file), Jobs::Threads { send, .. }) = (&self.file, jobs) {
            self.writer = Some(Arc::new(Writer::new(
                file.clone(),
                self.pending.clone(),
                send.clone(),
            )));
        }
        self
    }
}
