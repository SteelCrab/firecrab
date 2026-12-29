//! All blob futures run in one import task (buffer_unordered). Scope the
//! counter to that task, including nested toolbox and kernel downloads.
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use super::{Descriptor, ImageInstallTracker, Sha256Digest};

tokio::task_local! {
    static IMPORT: RefCell<Progress>;
}

struct Progress {
    tracker: ImageInstallTracker,
    alias: String,
    image: Option<(u64, Option<u64>)>,
    transfer: Transfer,
}

#[derive(Default)]
struct Transfer {
    offsets: HashMap<Sha256Digest, u64>,
    total: Option<u64>,
    done: u64,
    published: u64,
}

impl Transfer {
    fn record(&mut self, digest: &Sha256Digest, bytes: u64) {
        let offset = self.offsets.entry(digest.clone()).or_default();
        self.done = self
            .done
            .saturating_add(bytes.saturating_sub(*offset))
            .min(self.total.unwrap_or(u64::MAX));
        *offset = bytes.max(*offset);
    }
}

impl Progress {
    fn start(&mut self, step: &str, total: Option<u64>) {
        self.transfer = Transfer {
            total,
            ..Transfer::default()
        };
        self.tracker
            .import_step(&self.alias, step, None, Some((0, total)));
    }

    fn publish(&mut self) {
        let transfer = &mut self.transfer;
        if transfer.published != transfer.done {
            self.tracker
                .set_download_progress(&self.alias, transfer.done, transfer.total);
            transfer.published = transfer.done;
        }
    }
}

pub(crate) async fn follow<F: Future>(
    tracker: &ImageInstallTracker,
    alias: &str,
    load: F,
) -> F::Output {
    let progress = Progress {
        tracker: tracker.clone(),
        alias: alias.into(),
        image: None,
        transfer: Transfer::default(),
    };
    IMPORT
        .scope(RefCell::new(progress), async {
            tokio::pin!(load);
            loop {
                tokio::select! {
                    result = &mut load => {
                        IMPORT.with(|job| job.borrow_mut().publish());
                        return result;
                    }
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {
                        IMPORT.with(|job| job.borrow_mut().publish());
                    }
                }
            }
        })
        .await
}

pub(super) fn step(step: &str) {
    IMPORT.with(|cell| {
        let mut job = cell.borrow_mut();
        if step == "unpacking" {
            job.image = Some((job.transfer.done, job.transfer.total));
        }
        job.transfer = Transfer::default();
        job.tracker.import_step(&job.alias, step, None, job.image);
    });
}

// The cache and kernel installer can also run independently of an import.
pub(super) fn blobs(work: &[Descriptor]) {
    let _ = IMPORT.try_with(|cell| {
        let total = work
            .iter()
            .try_fold(0u64, |sum, item| sum.checked_add(item.size));
        let mut job = cell.borrow_mut();
        let step = if job.image.is_some() {
            "kernel"
        } else {
            "downloading"
        };
        job.start(step, total.filter(|size| *size > 0));
    });
}

pub(super) fn kernel(total: Option<u64>) {
    let _ = IMPORT.try_with(|cell| cell.borrow_mut().start("kernel", total));
}

pub(super) fn received(digest: &Sha256Digest, bytes: u64) {
    let _ = IMPORT.try_with(|cell| cell.borrow_mut().transfer.record(digest, bytes));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retried_layer_only_counts_new_bytes_even_above_four_gigabytes() {
        let digest = Sha256Digest::of_bytes(b"layer");
        let mut transfer = Transfer {
            total: Some(5_000_000_000),
            ..Transfer::default()
        };
        for bytes in [4_500_000_000, 3, 4_600_000_000] {
            transfer.record(&digest, bytes);
        }
        assert_eq!(transfer.done, 4_600_000_000);
        transfer.record(&digest, u64::MAX);
        assert_eq!(transfer.done, 5_000_000_000);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_kernel_length_has_its_own_bytes_and_updates_at_most_ten_times_per_second() {
        let tracker = ImageInstallTracker::default();
        tracker.begin("x").unwrap();
        follow(&tracker, "x", async {
            kernel(None);
            received(&Sha256Digest::of_bytes(b"k"), 111);
            tokio::time::sleep(Duration::from_millis(80)).await;
            assert_eq!(tracker.snapshot("x").downloaded_bytes, Some(0));
            tokio::time::sleep(Duration::from_millis(40)).await;
            let job = tracker.snapshot("x");
            assert_eq!(job.step.as_deref(), Some("kernel"));
            assert_eq!(job.total_bytes, None);
            assert_eq!(job.downloaded_bytes, Some(111));
        })
        .await;
    }
}
