use std::io::{self, IsTerminal};
use std::time::{Duration, Instant};

use firecrab_api_types::download::{self, Rate, Remaining};

use super::*;

pub(super) fn list(client: &ApiClient) -> Result<Vec<ImageInstallResponse>, Error> {
    match client.get("/api/oci/import") {
        Ok(jobs) => Ok(jobs),
        Err(ApiError::Http {
            status: 404 | 405, ..
        }) => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn start(
    client: &ApiClient,
    reference: String,
    wait: bool,
) -> Result<ImageInstallResponse, Error> {
    let request = OciImportRequest { reference };
    match client.post("/api/oci/import", &request) {
        Ok(job) => Ok(job),
        Err(ApiError::Http { status: 409, body })
            if wait && body.contains("import_in_progress") =>
        {
            if let Some(job) = list(client)?.into_iter().find(|job| {
                job.reference.as_deref() == Some(request.reference.trim())
                    && job.status == ImageInstallStatus::Running
            }) {
                return Ok(job);
            }
            // Older services do not list imports. Ask them for the exact alias.
            let inspect: OciInspectResponse = client.get_query(
                "/api/oci/inspect",
                &[("reference", request.reference.as_str())],
            )?;
            let job = status(client, &inspect.alias)?;
            if job.status != ImageInstallStatus::Running {
                return Err(ApiError::Http { status: 409, body }.into());
            }
            Ok(job)
        }
        Err(error) => Err(error.into()),
    }
}

fn status(client: &ApiClient, alias: &str) -> Result<ImageInstallResponse, Error> {
    if !is_alias(alias) {
        return Err(Error::InvalidAlias(alias.into()));
    }
    Ok(client.get(&format!("/api/oci/import/{alias}"))?)
}

pub(super) fn follow(
    client: &ApiClient,
    mut job: ImageInstallResponse,
    json: bool,
) -> Result<(), Error> {
    let mut line = Line::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::Wait(error.to_string()))?;
    let mut interrupt = std::pin::pin!(tokio::signal::ctrl_c());
    let mut changed = true;
    loop {
        if json && changed {
            println!(
                "{}",
                serde_json::to_string(&job).map_err(|error| Error::Wait(error.to_string()))?
            );
        } else if !json {
            line.draw(&job);
        }
        if job.status != ImageInstallStatus::Running {
            line.finish();
            if !json && !line.terminal() {
                print_import_snapshot(&job, false);
            }
            return match job.status {
                ImageInstallStatus::Succeeded => Ok(()),
                ImageInstallStatus::Failed => ensure_import_succeeded_or_active(&job),
                _ => Err(Error::Wait(format!(
                    "Import {} stopped. Try again.",
                    job.alias
                ))),
            };
        }
        let stopped = runtime
            .block_on(async {
                tokio::select! {
                    signal = &mut interrupt => signal.map(|_| true),
                    _ = tokio::time::sleep(Duration::from_millis(200)) => Ok(false)
                }
            })
            .map_err(|error| Error::Wait(error.to_string()))?;
        if stopped {
            return Err(Error::Wait(format!(
                "Stopped waiting. The import continues. Check it with firecrab image import-status {}",
                job.alias
            )));
        }
        let next = status(client, &job.alias)?;
        changed = next != job;
        job = next;
    }
}

pub(crate) struct Line {
    began: Instant,
    rate: Rate,
    kernel: bool,
    drawn: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            began: Instant::now(),
            rate: Rate::default(),
            kernel: false,
            drawn: false,
        }
    }
}

impl Line {
    pub(crate) fn terminal(&self) -> bool {
        io::stderr().is_terminal()
    }

    pub(crate) fn draw(&mut self, job: &ImageInstallResponse) {
        if self.terminal() {
            let width = crossterm::terminal::size().map_or(100, |(cols, _)| usize::from(cols));
            let text = self.text(job);
            eprint!(
                "\r\x1b[2K{}",
                text.chars()
                    .take(width.saturating_sub(1))
                    .collect::<String>()
            );
            self.drawn = true;
        }
    }

    pub(crate) fn finish(&mut self) {
        if std::mem::take(&mut self.drawn) {
            eprintln!();
        }
    }

    pub(super) fn text(&mut self, job: &ImageInstallResponse) -> String {
        let kernel = job.step.as_deref() == Some("kernel");
        if self.kernel != kernel {
            self.rate = Rate::default();
            self.kernel = kernel;
        }
        let step = match (job.status, job.step.as_deref()) {
            (ImageInstallStatus::Running, Some("waiting")) => "Waiting",
            (ImageInstallStatus::Running, Some("unpacking")) => "Unpacking",
            (ImageInstallStatus::Running, Some("building")) => "Building disk",
            (ImageInstallStatus::Running, Some("kernel")) => "Downloading kernel",
            (ImageInstallStatus::Running, Some("finishing")) => "Finishing",
            (ImageInstallStatus::Running, Some("downloading")) => "Downloading",
            (ImageInstallStatus::Running, _) => "Importing",
            (status, _) => install_status(status),
        };
        let name = job
            .alias
            .chars()
            .filter(|c| !c.is_control())
            .take(26)
            .collect::<String>();
        let mut text = name;
        if let Some(done) = job.downloaded_bytes {
            let total = job.total_bytes.filter(|n| *n > 0);
            if let Some(total) = total {
                let percent = (100. * done.min(total) as f64 / total as f64).round() as usize;
                let filled = (percent * 12 + 50) / 100;
                let _ = write!(
                    text,
                    " [{}{}] {percent:>3}%",
                    "━".repeat(filled),
                    "─".repeat(12 - filled)
                );
            }
            let _ = write!(text, " {}", download::amount(done, total));
            if job.status == ImageInstallStatus::Running
                && (kernel || job.step.as_deref() == Some("downloading"))
            {
                let reading = self.rate.sample(self.began.elapsed(), done, total);
                if let Some(speed) = reading.bytes_per_second {
                    let _ = write!(text, " {}/s", download::speed(speed));
                }
                if let Some(left) = reading.remaining {
                    let time = match left {
                        Remaining::Seconds(n) => format!("{n}s"),
                        Remaining::Minutes(n) => format!("{n}m"),
                    };
                    let _ = write!(text, " {time} left");
                }
            }
        }
        format!("{text} {step}")
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.finish();
    }
}
