use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::super::shell::{Limit, clean};
use super::{Apps, Problem, Run, valid_id};

const PROCESSES: &str = r#"
marked() {
    for proc in /proc/[0-9]*; do
        [ -r "$proc/environ" ] || continue
        case "$(cat "$proc/comm" 2>/dev/null)" in
            fc-window|dbus-*|dbus|systemd*|sshd*) continue;;
        esac
        grep -Fzxq "FIRECRAB_APP=$1" "$proc/environ" 2>/dev/null && printf '%s\n' "${proc##*/}"
    done
}
"#;

pub(super) fn scan() -> String {
    format!("{PROCESSES}\n{SCAN}")
}

const SCAN: &str = r#"
for file in /run/firecrab/apps/*/id; do
    [ -f "$file" ] && [ ! -L "$file" ] || continue
    head -c 128 "$file"; printf '\n'
done | sort -u | while read -r id; do
    case "$id" in ''|*[!A-Za-z0-9._-]*) continue;; esac
    for pid in $(marked "$id"); do
        since=$(awk '/^btime / {boot=$2} / \(/ {sub(/^.*\) /,""); printf "%.0f", boot+int($20/100)}' /proc/stat "/proc/$pid/stat" 2>/dev/null)
        bytes=$(awk '/^VmRSS:/ {printf "%.0f", $2*1024}' "/proc/$pid/status" 2>/dev/null)
        printf '%s %s %s\n' "$id" "$since" "${bytes:-0}"
    done
done
"#;

pub(super) fn runs(text: &str) -> BTreeMap<String, Run> {
    let mut runs = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        if let [id, since, memory] = fields.as_slice()
            && valid_id(id)
            && let (Ok(since), Ok(memory)) = (since.parse::<u64>(), memory.parse::<u64>())
        {
            let run = runs.entry((*id).to_string()).or_insert(Run {
                since,
                memory: 0,
                windows: None,
            });
            run.since = run.since.min(since);
            run.memory = run.memory.saturating_add(memory);
        }
    }
    runs
}

const CLOSE: &str = r#"
id=$1
if [ "$2" = ask ] && command -v timeout >/dev/null && command -v gapplication >/dev/null; then
    timeout 2 sh -c '
        id=$1
        for file in /run/firecrab/apps/*/id; do
            [ -f "$file" ] && [ ! -L "$file" ] && [ "$(head -c 129 "$file")" = "$id" ] || continue
            bus=${file%/id}/bus
            [ -S "$bus" ] || continue
            # The app made the link, so the account that owns the link sends the request.
            set -f
            set -- $(ls -nd "$bus")
            case $3:$4 in *[!0-9:]*|:*|*:) continue;; esac
            run=
            [ "$3" = 0 ] || run="setpriv --reuid=$3 --regid=$4 --init-groups"
            DBUS_SESSION_BUS_ADDRESS="unix:path=$bus" $run gapplication action "$id" quit &
        done
        wait
    ' sh "$id" >/dev/null 2>&1 || :
fi
wait_for_exit() {
    for n in 1 2 3 4 5; do
        [ -n "$(marked "$id")" ] || exit 0
        sleep 1
    done
}
wait_for_exit
for pid in $(marked "$id"); do kill -TERM "$pid" 2>/dev/null || :; done
wait_for_exit
for pid in $(marked "$id"); do kill -KILL "$pid" 2>/dev/null || :; done
"#;

impl Apps<'_> {
    /// The callback should return immediately, with true if it sent a native close request.
    pub fn close(&self, id: &str, ask_window: &mut dyn FnMut(&str) -> bool) -> Result<(), Problem> {
        if !valid_id(id) {
            return Err(Problem::Invalid);
        }
        let start = Instant::now();
        let request = if ask_window(id) { "sent" } else { "ask" };
        let time = Duration::from_secs(19)
            .checked_sub(start.elapsed())
            .ok_or(Problem::NoAnswer)?;
        let script = format!("export LC_ALL=C\n{PROCESSES}\n{CLOSE}");
        let result = self.shell.run(
            &self.vm,
            &script,
            &[id, request],
            Limit { time, bytes: 8192 },
        )?;
        if result.code != 0 {
            return Err(Problem::Program(
                String::from_utf8_lossy(&result.err)
                    .lines()
                    .take(20)
                    .map(clean)
                    .collect(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_background_child_counts_toward_memory_and_the_first_start_time() {
        let rows = runs("draw 110 50\ndraw 100 80\nwrong 0 x\n../bad 10 2");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows["draw"],
            Run {
                since: 100,
                memory: 130,
                windows: None
            }
        );
    }
}
