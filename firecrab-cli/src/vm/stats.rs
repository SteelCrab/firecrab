use std::io::{self, IsTerminal, Write};
use std::time::Duration;

use crossterm::{cursor, execute, queue, terminal};
use firecrab_api_types::{UsageResponse, VmStats};
use uuid::Uuid;

use super::{ApiClient, ApiError, Error, VmResponse, format_json};

pub(super) fn run(
    client: &ApiClient,
    targets: &[String],
    once: bool,
    json: bool,
) -> Result<(), Error> {
    if once || json || !io::stdout().is_terminal() {
        let mut usage = read(client)?;
        let ids = resolve(&usage, targets)?;
        filter(&mut usage, &ids);
        if json {
            println!("{}", format_json(&usage));
        } else {
            io::stdout().write_all(table(&usage, usize::MAX).as_bytes())?;
        }
        return Ok(());
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        // Register the interrupt before switching screens, even on a slow first read.
        tokio::select! {
            biased;
            signal = tokio::signal::ctrl_c() => signal.map_err(Error::from),
            result = follow(client, targets) => result,
        }
    });
    runtime.shutdown_background();
    result
}

struct Screen;

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            cursor::Show,
            terminal::EnableLineWrap,
            terminal::LeaveAlternateScreen
        );
    }
}

async fn follow(client: &ApiClient, targets: &[String]) -> Result<(), Error> {
    let mut watch = Watch::default();
    let mut size = terminal::size()?;
    let _screen = Screen;
    execute!(
        io::stdout(),
        terminal::EnterAlternateScreen,
        terminal::DisableLineWrap,
        cursor::Hide
    )?;
    let mut refresh = tokio::time::interval(Duration::from_secs(3));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut resize = tokio::time::interval(Duration::from_millis(150));
    loop {
        let request = async {
            refresh.tick().await;
            let client = client.clone();
            tokio::task::spawn_blocking(move || read(&client)).await
        };
        tokio::pin!(request);
        loop {
            tokio::select! {
                reply = &mut request => {
                    let reply = reply.map_err(io::Error::other)?;
                    // The first read says why it failed. Later ones try again.
                    let usage = if watch.last.is_none() { Some(reply?) } else { reply.ok() };
                    watch.update(usage, targets)?;
                    size = terminal::size()?;
                    watch.draw(size)?;
                    break;
                }
                _ = resize.tick() => {
                    let current = terminal::size()?;
                    if current != size {
                        size = current;
                        watch.draw(size)?;
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct Watch {
    last: Option<UsageResponse>,
    ids: Vec<String>,
    failed: bool,
}

impl Watch {
    fn update(&mut self, result: Option<UsageResponse>, targets: &[String]) -> Result<(), Error> {
        self.failed = result.is_none();
        let Some(mut usage) = result else {
            return Ok(());
        };
        if self.last.is_none() {
            self.ids = resolve(&usage, targets)?;
        }
        filter(&mut usage, &self.ids);
        self.last = Some(usage);
        Ok(())
    }

    fn rows(&self, width: usize, height: usize) -> Vec<String> {
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let mut rows = Vec::new();
        let mut note = String::new();
        if let Some(usage) = &self.last {
            let count = usage.vms.len();
            let overflow = count + 2 > height;
            let room = height.saturating_sub(usize::from(overflow));
            let stream = table(usage, width);
            let mut lines = stream.lines();
            let host = lines.next_back().unwrap_or_default();
            rows.extend(lines.take(room.saturating_sub(1)).map(str::to_owned));
            if room > 0 {
                rows.push(host.to_owned());
            }
            if overflow {
                note = format!("{} more", count.saturating_sub(room.saturating_sub(2)));
            }
        }
        if self.failed {
            if rows.len() == height {
                rows[0] = "Read failed, retrying".into();
            } else if note.is_empty() {
                note = "Read failed, retrying".into();
            } else {
                note.push_str(" - retrying");
            }
        }
        if !note.is_empty() {
            rows.push(note);
        }
        for line in &mut rows {
            // VM names are ASCII. Keep an invalid response from moving the cursor.
            *line = line
                .chars()
                .take(width)
                .map(|c| {
                    if c.is_ascii_graphic() || c == ' ' {
                        c
                    } else {
                        '?'
                    }
                })
                .collect();
        }
        rows
    }

    fn draw(&self, (width, height): (u16, u16)) -> io::Result<()> {
        let mut out = io::stdout().lock();
        queue!(out, terminal::Clear(terminal::ClearType::All))?;
        for (y, line) in self.rows(width.into(), height.into()).iter().enumerate() {
            queue!(out, cursor::MoveTo(0, y as u16))?;
            out.write_all(line.as_bytes())?;
        }
        out.flush()
    }
}

fn read(client: &ApiClient) -> Result<UsageResponse, Error> {
    match client.get("/api/usage") {
        Ok(usage) => return Ok(usage),
        Err(ApiError::Http {
            status: 404 | 405, ..
        }) => {}
        Err(error) => return Err(error.into()),
    }
    // Older services have two separate endpoints. Never return the environment.
    let list: Vec<VmResponse> = client.get("/api/vms")?;
    let host = match client.get_host_status() {
        Ok(host) => host,
        Err(ApiError::Http {
            status: 404 | 405, ..
        }) => Default::default(),
        Err(error) => return Err(error.into()),
    };
    let vms = list
        .into_iter()
        .map(|vm| VmStats {
            id: vm.id.to_string(),
            name: vm.name,
            state: vm.state,
            cpu: vm.cpu,
            ram: vm.ram,
            disk_gb: vm.disk_gb,
            cpu_usage_percent: vm.cpu_usage_percent,
            memory_used_mib: vm.memory_used_mib,
            memory_cached_mib: vm.memory_cached_mib,
            memory_total_mib: vm.memory_total_mib,
            disk_used_mib: vm.disk_used_mib,
            disk_total_mib: vm.disk_total_mib,
            disk_held_mib: vm.disk_held_mib,
            usage_history: vm.usage_history,
        })
        .collect();
    Ok(UsageResponse { host, vms })
}

fn resolve(usage: &UsageResponse, targets: &[String]) -> Result<Vec<String>, Error> {
    let mut keep = Vec::new();
    for target in targets {
        let id = Uuid::parse_str(target).ok().map(|id| id.to_string());
        let matches: Vec<_> = usage
            .vms
            .iter()
            .filter(|vm| {
                id.as_ref()
                    .map_or_else(|| vm.name == *target, |id| vm.id == *id)
            })
            .map(|vm| vm.id.as_str())
            .collect();
        match matches.as_slice() {
            [] => return Err(Error::VmNotFound(target.clone())),
            [id] => keep.push((*id).to_owned()),
            _ => {
                return Err(Error::AmbiguousStats {
                    name: target.clone(),
                    ids: matches.join(", "),
                });
            }
        }
    }
    Ok(keep)
}

fn filter(usage: &mut UsageResponse, ids: &[String]) {
    if !ids.is_empty() {
        usage.vms.retain(|vm| ids.contains(&vm.id));
    }
}

fn table(usage: &UsageResponse, columns: usize) -> String {
    let amount = if columns < 56 { 12 } else { 20 };
    let width = usage
        .vms
        .iter()
        .map(|vm| vm.name.len())
        .max()
        .unwrap_or(0)
        .min(columns.saturating_sub(12 + amount * 2))
        .max(4);
    let mut text = format!(
        "{:<width$}  {:>6}  {:>amount$}  {:>amount$}\n",
        "NAME", "CPU", "MEMORY (MiB)", "DISK (MiB)"
    );
    let mut row = |name: &str, cpu: Option<f32>, memory, disk| {
        let cpu = cpu.map_or_else(|| "-".into(), |v| format!("{v:.1}%"));
        text.push_str(&format!(
            "{name:<width$.width$}  {cpu:>6}  {:>amount$}  {:>amount$}\n",
            pair(memory),
            pair(disk)
        ));
    };
    for vm in &usage.vms {
        let (used, total) = vm.disk();
        row(
            &vm.name,
            vm.cpu_usage_percent,
            (vm.memory_used_mib, Some(u64::from(vm.ram))),
            (used, Some(total)),
        );
    }
    let host = &usage.host;
    let total = (host.memory_total_mib > 0).then_some(host.memory_total_mib);
    let used = total.and_then(|size| {
        size.checked_sub(host.memory_free_mib.unwrap_or(host.memory_available_mib))
    });
    row(
        "HOST",
        host.cpu_usage_percent,
        (used, total),
        (host.disk_used_mib, host.disk_total_mib),
    );
    text
}

fn pair((used, total): (Option<u64>, Option<u64>)) -> String {
    let number = |n: Option<u64>| n.map_or_else(|| "-".into(), |n| n.to_string());
    format!("{} / {}", number(used), number(total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(names: &[&str]) -> UsageResponse {
        let vms = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                serde_json::from_value(serde_json::json!({
                "id":i.to_string(), "name":name, "cpu":1, "ram":512, "diskGb":2, "state":"running"
            })).unwrap()
            })
            .collect();
        UsageResponse {
            host: Default::default(),
            vms,
        }
    }

    #[test]
    fn a_live_selection_tracks_ids_through_a_rename_an_outage_and_a_deletion() {
        let targets = ["web".into()];
        let mut watch = Watch::default();
        watch.update(None, &targets).unwrap();
        assert!(watch.rows(80, 6)[0].contains("retry"));
        watch.update(Some(sample(&["web"])), &targets).unwrap();
        watch
            .update(Some(sample(&["app", "web"])), &targets)
            .unwrap();
        watch.update(None, &targets).unwrap();
        let stale = watch.rows(80, 6).join("\n");
        assert!(stale.contains("app") && !stale.contains("web") && stale.contains("retry"));
        let mut next = sample(&["app", "web"]);
        next.vms.remove(0);
        watch.update(Some(next), &targets).unwrap();
        let rows = watch.rows(80, 6);
        assert_eq!(rows.len(), 2);
        assert!(rows[1].starts_with("HOST"));
    }

    #[test]
    fn every_refresh_fits_the_new_terminal_size_and_counts_hidden_sandboxes() {
        let mut watch = Watch::default();
        watch
            .update(
                Some(sample(
                    &["a-long-sandbox-name-that-would-wrap-in-the-terminal"; 60],
                )),
                &[],
            )
            .unwrap();
        for (width, height) in [
            (80, 40),
            (28, 4),
            (60, 3),
            (80, 62),
            (10, 2),
            (5, 1),
            (0, 0),
        ] {
            let lines = watch.rows(width, height);
            assert!(lines.len() <= height);
            assert!(
                lines
                    .iter()
                    .all(|line| line.len() <= width && !line.contains(['\n', '\r']))
            );
            if height >= 3 {
                assert!(lines[0].starts_with("NAME"));
                assert!(lines.iter().any(|line| line.starts_with("HOST")));
            }
            if (3..62).contains(&height) {
                assert_eq!(lines.last().unwrap(), &format!("{} more", 63 - height));
            }
        }
    }
}
