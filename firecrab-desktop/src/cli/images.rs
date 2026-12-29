use std::io::{BufRead, BufReader};

use super::*;
use crate::session::imports::Job;

impl Cli {
    pub(super) fn wait_supported(&self) -> Result<bool, String> {
        let path = self.path()?;
        let help = self.help(&path);
        Ok(*help.wait.get_or_init(|| {
            run(
                self.words(),
                &path,
                &["image", "import", "--help"],
                Some(READ_LIMIT),
            )
            .is_ok_and(|output| output.ok && output.out.contains("--wait"))
        }))
    }

    pub(super) fn shell_reference(&self, reference: &str) -> Result<String, String> {
        if reference != "ubuntu:latest" {
            return Ok(reference.into());
        }
        let digest = self.inspect_ubuntu()?;
        let _ = self.ubuntu_pin.set(Some(digest.clone()));
        Ok(format!("ubuntu@{digest}"))
    }

    // Inspect only if a saved or running digest needs a name, at most once per client.
    pub(super) fn pinned_ubuntu(&self, alias: &str) -> bool {
        let Some(short) = alias
            .strip_prefix("ubuntu-sha256-")
            .filter(|s| s.len() == 12)
        else {
            return false;
        };
        self.ubuntu_pin
            .get_or_init(|| self.inspect_ubuntu().ok())
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .is_some_and(|hex| hex.starts_with(short))
    }

    fn inspect_ubuntu(&self) -> Result<String, String> {
        // shell pins the host manifest of 26.04. The tag itself is a reserved catalog alias.
        #[derive(Deserialize)]
        struct Pin {
            digest: String,
        }
        let pin: Pin = self.read(&["image", "inspect", "ubuntu:26.04", "--json"])?;
        Ok(pin.digest)
    }

    pub(super) fn wait_for_image(
        &self,
        reference: &str,
        progress: &mut dyn FnMut(Option<Job>),
    ) -> Result<String, String> {
        let words = self.words();
        let mut child = piped(
            &self.path()?,
            &["image", "import", reference, "--wait", "--json"],
        )
        .spawn()
        .map_err(|e| e.to_string())?;
        let err = child.stderr.take().map(drain);
        let mut last = None;
        if let Some(stdout) = child.stdout.take() {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(job) = serde_json::from_str::<Job>(&line) {
                    progress(Some(job.clone()));
                    last = Some(job);
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let err = err.and_then(|h| h.join().ok()).unwrap_or_default();
        if let Some(job) = last {
            if status.success() && job.status == "succeeded" {
                return Ok(job.alias);
            }
            if job.status == "idle" || job.status == "running" {
                return Err(words.t("sandbox.download_stopped").into());
            }
            if let Some(last) = job.log.trim().lines().next_back() {
                // A leading bracket marks JSON to the issue formatter.
                let reason = last
                    .strip_prefix('[')
                    .and_then(|text| text.split_once("] "))
                    .filter(|(stamp, _)| {
                        stamp.len() == 8
                            && stamp.as_bytes()[2] == b':'
                            && stamp.as_bytes()[5] == b':'
                    })
                    .map_or(last, |(_, detail)| detail);
                return Err(reason.to_owned());
            }
        }
        let error = String::from_utf8_lossy(&err);
        if error.contains("alias_collision") && reference.starts_with("ubuntu@sha256:") {
            let digest = reference.trim_start_matches("ubuntu@");
            let images: Vec<ImageRow> = self.read(&["image", "list", "--json"])?;
            if let Some(row) = images
                .into_iter()
                .find(|row| row.installed && row.version == digest)
            {
                return Ok(row.alias);
            }
        }
        if error.trim().is_empty() {
            return Err(words.t("sandbox.download_stopped").into());
        }
        Err(error.trim().into())
    }
}
