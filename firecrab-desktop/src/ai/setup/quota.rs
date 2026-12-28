use super::*;
use crate::ai::catalog::Quota;
use std::sync::mpsc::{Receiver, TryRecvError};

fn percent(value: &Value) -> Option<f64> {
    value.as_f64().filter(|p| (0.0..=100.0).contains(p))
}

fn go(v: &Value) -> Vec<Limit> {
    let usage = &v["data"]["go"]["usage"];
    [
        ("rolling", Some(300)),
        ("weekly", Some(10080)),
        ("monthly", None),
    ]
    .into_iter()
    .filter_map(|(key, minutes)| {
        let entry = &usage[key];
        let used = percent(&entry["percent"])?;
        let resets = entry["resetsAt"]
            .as_u64()
            .map(|s| if s > 10_000_000_000 { s / 1000 } else { s });
        Some(Limit {
            id: String::new(),
            minutes,
            used: Some(used),
            resets,
        })
    })
    .collect()
}

fn remaining(v: &Value, limits: &mut Vec<Limit>) {
    if limits.len() >= 2 {
        return;
    }
    if let Some(f) = v["remaining_fraction"]
        .as_f64()
        .filter(|n| (0.0..=1.0).contains(n))
    {
        limits.push(Limit {
            used: Some(((1.0 - f) * 1000.0).round() / 10.0),
            minutes: v["window_minutes"].as_u64(),
            resets: v["reset_time"].as_u64(),
            ..Default::default()
        });
    } else if let Some(rows) = v.as_array() {
        for row in rows {
            remaining(row, limits)
        }
    } else if let Some(obj) = v.as_object() {
        for child in obj.values() {
            remaining(child, limits)
        }
    }
}

pub(super) fn read(host: &dyn Host, vm: &str, p: Provider, tx: &Sender<Msg>, stop: &Receiver<()>) {
    let args = match p.entry().quota {
        Quota::Usage => "usage --json",
        Quota::Limits => "api --standalone experimental.usage.limits",
        _ => return,
    };
    let program = account::command(p, &format!("{} {args}", account::binary(p)));
    let Ok(wire) = host
        .open(vm, &remote_line("/root", &program))
        .and_then(Wire::child)
    else {
        return;
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30)
        && matches!(stop.try_recv(), Err(TryRecvError::Empty))
    {
        for got in wire.take(16) {
            match got {
                Got::Line(v) => {
                    let mut limits = vec![];
                    if p.entry().quota == Quota::Limits {
                        limits = go(&v)
                    } else {
                        remaining(&v, &mut limits)
                    }
                    if !limits.is_empty() {
                        let _ = tx.send(Msg::Limits(vm.into(), p, limits));
                        return;
                    }
                }
                Got::Ended { .. } => return,
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_invalid_go_allowances_leave_the_cell_empty() {
        assert!(go(&json!({"data":null})).is_empty());
        let rows = go(
            &json!({"data":{"go":{"usage":{"rolling":{"percent":13,"resetsAt":1880000000000_u64},"weekly":{"percent":101}}}}}),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].used, Some(13.));
        assert_eq!(rows[0].minutes, Some(300));
        assert_eq!(rows[0].resets, Some(1880000000));
    }
    #[test]
    fn quota_fractions_are_remaining_capacity_not_usage() {
        let mut rows = vec![];
        remaining(
            &json!({"groups":[{"remaining_fraction":0.68},{"remaining_amount":42}]}),
            &mut rows,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].used, Some(32.));
    }
}
