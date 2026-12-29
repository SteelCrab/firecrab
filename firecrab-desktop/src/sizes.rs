//! Numbers are edited as text. Commands only see validated CPU, MiB and GiB counts.
use crate::lang::Lang;
use crate::plans::Resources;
use crate::words::Words;
use serde::Serialize;

use firecrab_api_types::{MAX_RAM_MIB, RAM_STEP_MIB, is_valid_ram_mib};

pub const NAMES: [&str; 4] = ["guide.light", "guide.medium", "guide.large", "sizes.extra"];
pub const LABELS: [&str; 3] = ["field.cpu", "field.memory", "field.disk"];

pub type Rules = [Rule; 3];
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Rule {
    pub min: u32,
    pub max: u32,
    pub memory: bool,
    pub disk: bool,
    pub service: bool,
    pub optional: bool,
    pub original: Option<u32>,
    pub free: Option<u32>,
}

pub fn sandbox(limits: Option<&Resources>, minimum: u32) -> Rules {
    let cpu = limits.map_or(32, |r| r.cpu.min(32));
    let ram = limits.map_or(MAX_RAM_MIB, |r| r.memory_mib.min(MAX_RAM_MIB));
    let disk = limits.map_or(500, |r| r.disk_gib.min(500));
    [
        Rule {
            min: 1,
            max: cpu,
            ..Rule::default()
        },
        Rule {
            min: RAM_STEP_MIB,
            max: ram / RAM_STEP_MIB * RAM_STEP_MIB,
            memory: true,
            ..Rule::default()
        },
        Rule {
            min: minimum.max(1),
            max: disk,
            disk: true,
            ..Rule::default()
        },
    ]
}

pub fn command(path: &str, name: &str) -> Option<Rule> {
    match (path, name) {
        ("vm create" | "vm run" | "vm update" | "shell", name) => {
            let index = ["--cpu", "--ram", "--disk-gb"]
                .iter()
                .position(|key| *key == name)?;
            Some(sandbox(None, 1)[index])
        }
        ("volume create", "--size") => Some(Rule {
            min: 1,
            max: u32::from(u16::MAX),
            disk: true,
            ..Rule::default()
        }),
        _ => None,
    }
}

// An invalid non-empty draft must not turn into a valid argument in a different unit.
pub fn argument(text: &str, n: Option<u32>) -> String {
    if text.is_empty() {
        String::new()
    } else {
        n.unwrap_or(0).to_string()
    }
}

pub fn service(host: &Resources, minimum: u32, free: Option<u32>) -> Rules {
    let base = Rule {
        service: true,
        ..Rule::default()
    };
    [
        Rule {
            min: 1,
            max: host.cpu,
            ..base
        },
        Rule {
            min: 512,
            max: host.memory_mib,
            memory: true,
            ..base
        },
        Rule {
            min: minimum.max(1),
            max: 65536,
            disk: true,
            free,
            ..base
        },
    ]
}

pub fn preset(i: usize, service: bool) -> (u32, u32) {
    let cpu = (if service { 2 } else { 1 }) << i;
    (cpu, cpu * 2048)
}

pub fn selected(cpu: u32, ram: u32, service: bool) -> Option<usize> {
    (0..4).find(|&i| preset(i, service) == (cpu, ram))
}

pub fn fits(i: usize, rules: &Rules) -> bool {
    let (cpu, ram) = preset(i, rules[0].service);
    cpu <= rules[0].max && ram <= rules[1].max
}

fn separator(lang: Lang) -> char {
    match lang {
        Lang::Ar => '٫',
        Lang::De
        | Lang::Es
        | Lang::Fr
        | Lang::Id
        | Lang::It
        | Lang::Pl
        | Lang::PtBr
        | Lang::Ru
        | Lang::Tr
        | Lang::Vi => ',',
        _ => '.',
    }
}

fn digit(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return c.to_digit(10);
    }
    ['٠', '۰', '०', '০', '๐', '０']
        .into_iter()
        .find_map(|zero| (c as u32).checked_sub(zero as u32).filter(|&n| n < 10))
}

impl Rule {
    pub fn with_original(self, value: u32) -> Self {
        Self {
            original: Some(value),
            ..self
        }
    }

    pub fn accepts(self, n: u32) -> bool {
        Some(n) == self.original
            || ((self.min..=self.max).contains(&n)
                && (!self.memory || self.service || is_valid_ram_mib(n)))
    }

    pub fn display(self, n: u32, lang: Lang) -> String {
        if !self.memory {
            return n.to_string();
        }
        let tenths = (u64::from(n) * 10 + 512) / 1024;
        if tenths.is_multiple_of(10) {
            return (tenths / 10).to_string();
        }
        format!("{}{}{}", tenths / 10, separator(lang), tenths % 10)
    }

    /// A rounded display is not a replacement for the exact settings read from the host.
    pub fn read(self, text: &str, lang: Lang, exact: Option<u32>) -> Option<u32> {
        let text = text.trim();
        if let Some(n) = exact
            && text == self.display(n, lang)
        {
            return self.accepts(n).then_some(n);
        }
        if text.is_empty() {
            return None;
        }
        let mut whole = 0u32;
        let mut fraction = 0u64;
        let mut scale = 1u64;
        let mut decimal = false;
        let mut remainder = false;
        for c in text.chars() {
            if self.memory && !decimal && (c == '.' || c == separator(lang)) {
                decimal = true;
            } else if decimal {
                // All MiB rounding boundaries have at most eleven decimal places.
                let d = digit(c)?;
                if scale < 100_000_000_000 {
                    scale *= 10;
                    fraction = fraction * 10 + u64::from(d);
                } else {
                    remainder |= d != 0;
                }
            } else {
                whole = whole.checked_mul(10)?.checked_add(digit(c)?)?;
            }
        }
        if decimal && scale == 1 {
            return None;
        }
        let n = if self.memory {
            let base = u64::from(whole) * 1024;
            if self.service {
                let part = fraction * 1024;
                let max = u64::from(self.max);
                let room = max.saturating_sub(base).min(1024) * scale;
                let above = base > max || part > room;
                // The displayed host limit may round up to the next tenth.
                let tenths = (max * 10 + 512) / 1024;
                if above
                    && !remainder
                    && u64::from(whole) == tenths / 10
                    && fraction * 10 == (tenths % 10) * scale
                {
                    return self.accepts(self.max).then_some(self.max);
                }
                if above
                    || (part == room && remainder)
                    || (base == 0 && part < u64::from(self.min) * scale)
                {
                    return None;
                }
            }
            let step = if self.service { 1 } else { RAM_STEP_MIB };
            let units = u64::from(1024 / step);
            let part = ((fraction * units + scale / 2) / scale) as u32 * step;
            u32::try_from(base).ok()?.checked_add(part)?
        } else {
            whole
        };
        self.accepts(n).then_some(n)
    }

    pub fn step(self, value: u32, up: bool) -> Option<u32> {
        let step = if self.memory {
            if value < 1024 || (!up && value == 1024) {
                RAM_STEP_MIB
            } else {
                1024
            }
        } else if self.service && self.disk {
            16
        } else {
            1
        };
        let n = if up {
            (value / step)
                .saturating_add(1)
                .saturating_mul(step)
                .min(self.max)
        } else {
            (value.saturating_sub(1) / step * step)
                .max(self.min)
                .min(self.max)
        };
        (self.accepts(n) && if up { n > value } else { n < value }).then_some(n)
    }

    pub fn unit(self, w: Words) -> String {
        if self.memory || self.disk {
            w.t("unit.gb").replace("{count}", "").trim().into()
        } else {
            w.t("sizes.cores").into()
        }
    }

    pub fn warning(self, n: u32) -> bool {
        self.free
            .is_some_and(|free| n.saturating_sub(self.min) > free)
    }

    pub fn invalid(self, text: &str, n: Option<u32>) -> bool {
        n.is_none() && !(self.optional && text.is_empty())
    }

    pub fn hint(self, text: &str, n: Option<u32>, w: Words) -> String {
        if self.disk && self.min > self.max {
            return w.t("edit.limit").into();
        }
        let min = self.display(self.min, w.lang);
        let max = self.display(self.max, w.lang);
        let key = if self.invalid(text, n) {
            "sizes.range"
        } else if self.disk && self.service {
            if let Some(free) = self.free {
                let key = if self.warning(n.unwrap_or_default()) {
                    "sizes.exceeds"
                } else {
                    "sizes.free"
                };
                return w.fill(key, &[("free", &w.gb(free))]);
            }
            "edit.shrink"
        } else if self.disk && self.original.is_some() {
            "sizes.grow"
        } else {
            "sizes.max"
        };
        w.fill(key, &[("min", &min), ("max", &max)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_forms_use_the_sandbox_memory_steps_and_volume_capacity() {
        let ram = command("shell", "--ram").unwrap();
        assert_eq!(ram.read("3", Lang::En, None), Some(3072));
        assert!(!ram.accepts(900));
        assert!(command("volume create", "--size").unwrap().accepts(128));
        assert!(command("vm list", "--limit").is_none());
    }

    #[test]
    fn every_face_accepts_and_steps_through_the_same_numbers() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/data/sizes.json")).unwrap();
        let [cpu, ram, disk] = sandbox(None, 16);
        let host = Resources {
            cpu: 10,
            memory_mib: 24576,
            disk_gib: 65536,
        };
        let [_, service_ram, service_disk] = service(&host, 64, None);
        for row in cases {
            let r = match row[0].as_str().unwrap() {
                "cpu" => cpu,
                "disk" => disk,
                "ram" => ram,
                "limitedRam" => Rule { max: 3968, ..ram },
                "serviceRam" => service_ram,
                "roundedLimit" => Rule {
                    max: 2047,
                    ..service_ram
                },
                "volume" => command("volume create", "--size").unwrap(),
                "serviceDisk" => service_disk,
                _ => panic!("{row}"),
            };
            let lang = Lang::of(row[1].as_str().unwrap()).unwrap();
            let value = r.read(row[2].as_str().unwrap(), lang, None);
            assert_eq!(serde_json::json!(value), row[3], "{row}");
            if row.as_array().unwrap().len() > 4 {
                for (i, up) in [false, true].into_iter().enumerate() {
                    assert_eq!(
                        serde_json::json!(r.step(value.unwrap(), up)),
                        row[4 + i],
                        "{row}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_disk_larger_than_the_limit_never_shows_a_reversed_range() {
        let host = Resources {
            cpu: 2,
            memory_mib: 4096,
            disk_gib: 64,
        };
        let disk = sandbox(Some(&host), 128)[2].with_original(128);
        assert!(disk.accepts(128));
        assert!(!disk.accepts(129));
        for text in ["128", "129"] {
            assert_eq!(
                disk.hint(text, disk.read(text, Lang::En, None), Words::EN),
                Words::EN.t("edit.limit")
            );
        }
    }

    #[test]
    fn an_unchanged_field_keeps_its_exact_value_even_above_a_late_limit() {
        let host = Resources {
            cpu: 2,
            memory_mib: 4096,
            disk_gib: 64,
        };
        let rules = service(&host, 64, Some(33));
        let ram = rules[1].with_original(8000);
        let capped = sandbox(
            Some(&Resources {
                cpu: 2,
                memory_mib: 8000,
                disk_gib: 16,
            }),
            8,
        )[1];
        assert_eq!(capped.read("7.8", Lang::En, None), Some(7936));
        assert_eq!(ram.display(8000, Lang::De), "7,8");
        assert_eq!(ram.read("7,8", Lang::De, Some(8000)), Some(8000));
        assert_eq!(ram.read("7,7", Lang::De, Some(8000)), None);
        assert_eq!(selected(4, 8000, true), None);
        assert_eq!(selected(4, 8192, true), Some(1));
        assert_eq!(selected(2, 8192, true), None);
        assert_eq!(
            [0, 1, 2, 3].map(|i| fits(i, &rules)),
            [true, false, false, false]
        );
        assert!(!rules[2].warning(97));
        assert!(rules[2].warning(98));
    }
}
