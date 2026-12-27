//! A recurring time is local to an IANA zone. A one-time date carries its own UTC offset.

use crate::commands::Form;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Mon,
        Self::Tue,
        Self::Wed,
        Self::Thu,
        Self::Fri,
        Self::Sat,
        Self::Sun,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Mon => "plan.when.mon",
            Self::Tue => "plan.when.tue",
            Self::Wed => "plan.when.wed",
            Self::Thu => "plan.when.thu",
            Self::Fri => "plan.when.fri",
            Self::Sat => "plan.when.sat",
            Self::Sun => "plan.when.sun",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Mon => "Mon",
            Self::Tue => "Tue",
            Self::Wed => "Wed",
            Self::Thu => "Thu",
            Self::Fri => "Fri",
            Self::Sat => "Sat",
            Self::Sun => "Sun",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Days {
    Daily,
    Weekdays,
    Weekend,
    On(Vec<Weekday>),
    Once { date: String, offset: String },
}

impl Days {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Daily => "plan.when.daily",
            Self::Weekdays => "plan.when.weekdays",
            Self::Weekend => "plan.when.weekend",
            Self::On(_) => "plan.when.on",
            Self::Once { .. } => "plan.when.once",
        }
    }

    fn read(days: &str) -> Option<Self> {
        if days == "*" {
            return Some(Self::Daily);
        }
        if days.eq_ignore_ascii_case("Mon-Fri") {
            return Some(Self::Weekdays);
        }
        let mut chosen = Vec::new();
        for name in days.split(',') {
            let day = Weekday::ALL
                .into_iter()
                .find(|day| day.name().eq_ignore_ascii_case(name))?;
            if !chosen.contains(&day) {
                chosen.push(day);
            }
        }
        if chosen.len() == 2 && chosen.contains(&Weekday::Sat) && chosen.contains(&Weekday::Sun) {
            return Some(Self::Weekend);
        }
        Some(Self::On(chosen))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    pub days: Days,
    /// HH:MM. A saved one-time schedule can also have seconds.
    pub time: String,
}

impl When {
    pub fn cron(&self) -> Option<String> {
        let (hour, minute) = clock(&self.time)?;
        let days = match &self.days {
            Days::Daily => "*".into(),
            Days::Weekdays => "Mon-Fri".into(),
            Days::Weekend => "Sat,Sun".into(),
            Days::On(days) if !days.is_empty() => {
                days.iter().map(|d| d.name()).collect::<Vec<_>>().join(",")
            }
            _ => return None,
        };
        Some(format!("{minute} {hour} * * {days}"))
    }

    /// None leaves the original expression in a text field.
    pub fn from_cron(line: &str) -> Option<Self> {
        let mut parts = line.split_whitespace();
        let minute = number(parts.next()?, 59)?;
        let hour = number(parts.next()?, 23)?;
        if parts.next()? != "*" || parts.next()? != "*" {
            return None;
        }
        let days = Days::read(parts.next()?)?;
        parts.next().is_none().then(|| Self {
            days,
            time: format!("{hour:02}:{minute:02}"),
        })
    }

    pub fn at(&self) -> Option<String> {
        let Days::Once { date, offset } = &self.days else {
            return None;
        };
        if !valid_date(date) || !valid_offset(offset) {
            return None;
        }
        let suffix = if self.time.len() == 5 { ":00" } else { "" };
        let time = format!("{}{suffix}", self.time);
        valid_time(&time).then(|| format!("{date}T{time}{offset}"))
    }

    pub fn from_at(stamp: &str) -> Option<Self> {
        let (date, tail) = stamp.split_once(['T', 't'])?;
        let (time, offset) = tail.split_at(tail.find(['Z', 'z', '+', '-'])?);
        if !valid_date(date) || !valid_offset(offset) || !valid_time(time) {
            return None;
        }
        Some(Self {
            days: Days::Once {
                date: date.into(),
                offset: offset.to_ascii_uppercase(),
            },
            time: time.strip_suffix(":00").unwrap_or(time).into(),
        })
    }

    pub fn read(form: &Form) -> Option<Self> {
        match (form.value("--cron"), form.value("--at")) {
            ("", at) => Self::from_at(at),
            (cron, "") => Self::from_cron(cron),
            _ => None,
        }
    }

    /// Changes the timing as a unit. Invalid input leaves the old timing in place.
    pub fn put(&self, form: &mut Form, zone: &str) -> bool {
        let (cron, at, zone) = if let Some(cron) = self.cron()
            && !zone.trim().is_empty()
        {
            (cron, String::new(), zone)
        } else if let Some(at) = self.at() {
            (String::new(), at, "")
        } else {
            return false;
        };
        form.set("--cron", cron);
        form.set("--at", at);
        form.set("--time-zone", zone);
        true
    }
}

fn number(s: &str, max: u8) -> Option<u8> {
    if s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| *n <= max)
}

fn clock(s: &str) -> Option<(u8, u8)> {
    let (hour, minute) = s.split_once(':')?;
    if hour.len() != 2 || minute.len() != 2 {
        return None;
    }
    Some((number(hour, 23)?, number(minute, 59)?))
}

fn valid_time(time: &str) -> bool {
    let Some((hour_minute, seconds)) = time.rsplit_once(':') else {
        return false;
    };
    let (seconds, fraction) = seconds
        .split_once('.')
        .map_or((seconds, None), |(s, f)| (s, Some(f)));
    clock(hour_minute).is_some()
        && seconds.len() == 2
        && number(seconds, 59).is_some()
        && fraction.is_none_or(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_offset(offset: &str) -> bool {
    offset.eq_ignore_ascii_case("Z") || offset.strip_prefix(['+', '-']).and_then(clock).is_some()
}

fn valid_date(date: &str) -> bool {
    let Some((year, rest)) = date.split_once('-') else {
        return false;
    };
    let Some((month, day)) = rest.split_once('-') else {
        return false;
    };
    if year.len() != 4
        || !year.bytes().all(|b| b.is_ascii_digit())
        || month.len() != 2
        || day.len() != 2
    {
        return false;
    }
    let Ok(year) = year.parse::<u16>() else {
        return false;
    };
    let end = match number(month, 12) {
        Some(2)
            if year.is_multiple_of(400)
                || (year.is_multiple_of(4) && !year.is_multiple_of(100)) =>
        {
            29
        }
        Some(2) => 28,
        Some(4 | 6 | 9 | 11) => 30,
        Some(1..=12) => 31,
        _ => return false,
    };
    number(day, end).is_some_and(|d| d != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_recurring_time_reads_back_at_both_ends_of_the_day() {
        for days in [
            Days::Daily,
            Days::Weekdays,
            Days::Weekend,
            Days::On(vec![Weekday::Sun, Weekday::Wed]),
        ] {
            for time in ["00:00", "09:07", "23:59"] {
                let when = When {
                    days: days.clone(),
                    time: time.into(),
                };
                let cron = when.cron().unwrap();
                assert_eq!(When::from_cron(&cron).unwrap(), when);
                assert_eq!(when.at(), None);
            }
        }
        assert_eq!(When::from_cron("0 9 * * MON-FRI").unwrap().time, "09:00");
        assert_eq!(
            When::from_cron("59 23 * * Sun,Sat").unwrap().days,
            Days::Weekend
        );
    }

    #[test]
    fn a_monthly_or_more_complicated_schedule_stays_as_text() {
        for cron in [
            "*/5 9 * * *",
            "0 9 1 * *",
            "0 9 * 2 *",
            "0 9 * * Tue-Sat",
            "0 9 * * 0",
            "0 9 * *",
            "0 9 * * * *",
            "0 24 * * *",
            "60 23 * * *",
            "0 +1 * * *",
        ] {
            assert_eq!(When::from_cron(cron), None, "{cron}");
        }
    }

    #[test]
    fn a_one_time_date_keeps_its_local_day_and_offset_across_midnight() {
        for at in [
            "2028-02-29T00:00:00+14:00",
            "2031-12-31T23:59:00-12:00",
            "2000-02-29T00:00:00Z",
            "2028-04-30T02:15:30.123+05:45",
        ] {
            let when = When::from_at(at).unwrap();
            assert_eq!(when.at().as_deref(), Some(at));
            assert_eq!(when.cron(), None);
        }
        for at in [
            "2100-02-29T00:00:00Z",
            "2027-04-31T09:00:00Z",
            "2027-03-00T09:00:00Z",
            "2027-13-01T09:00:00Z",
            "2027-01-01T24:00:00Z",
            "2027-01-01T23:59:00",
            "2027-01-01T23:59:00+24:00",
            "2027-01-01T23:59:00+01:60",
            "2027-01-01T23:59:00+08",
            "2027-01-01T23:59:00.한Z",
        ] {
            assert_eq!(When::from_at(at), None, "{at}");
        }
    }
}
