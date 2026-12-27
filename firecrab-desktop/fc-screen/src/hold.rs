use std::time::{Duration, Instant};

pub const BUSY: &str = "A person is using the screen and will give it back.";
pub const AGAIN: &str = "A person used the screen in between. Look again before you go on.";
const OTHER: &str = "Another agent used the screen. Look again before you go on.";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Holder {
    #[default]
    Nobody,
    Agent(u64),
    Person(u64),
}

impl Holder {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nobody => "nobody",
            Self::Agent(_) => "agent",
            Self::Person(_) => "person",
        }
    }
}

#[derive(Default)]
pub struct Hold {
    pub who: Holder,
    until: Option<Instant>,
    after_person: bool,
    last_agent: Option<u64>,
}

impl Hold {
    pub fn begin(&mut self, id: u64) -> Result<&'static str, &'static str> {
        if self.who != Holder::Nobody {
            return Err(BUSY);
        }
        self.who = Holder::Agent(id);
        Ok(if std::mem::take(&mut self.after_person) {
            AGAIN
        } else if self.last_agent.is_some_and(|last| last != id) {
            OTHER
        } else {
            ""
        })
    }

    pub fn finish(&mut self, id: u64, acted: bool) -> bool {
        if self.who != Holder::Agent(id) {
            return false;
        }
        if acted {
            self.last_agent = Some(id);
        }
        self.who = Holder::Nobody;
        true
    }

    pub fn take(&mut self, stream: u64) {
        self.who = Holder::Person(stream);
        self.until = None;
    }

    pub fn give(&mut self, stream: u64) {
        if self.who == Holder::Person(stream) {
            self.who = Holder::Nobody;
            self.after_person = true;
            self.until = None;
            self.last_agent = None;
        }
    }

    pub fn lost(&mut self, stream: u64, now: Instant) {
        if self.who == Holder::Person(stream) {
            self.until = Some(now + Duration::from_secs(30));
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if let Holder::Person(stream) = self.who
            && self.until.is_some_and(|t| now >= t)
        {
            self.give(stream);
        }
    }

    pub fn connected(&mut self, stream: u64, now: Instant) {
        self.tick(now);
        if self.until.take().is_some() {
            self.who = Holder::Person(stream);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_can_give_back_a_screen() {
        use Holder::*;
        for (start, after) in [
            (Nobody, [Agent(1), Person(2), Nobody, Nobody, Nobody]),
            (Agent(1), [Agent(1), Person(2), Agent(1), Nobody, Agent(1)]),
            (
                Person(2),
                [Person(2), Person(2), Nobody, Person(2), Person(2)],
            ),
        ] {
            for (step, expected) in after.into_iter().enumerate() {
                let mut hold = Hold {
                    who: start,
                    ..Hold::default()
                };
                match step {
                    0 => {
                        let _ = hold.begin(1);
                    }
                    1 => {
                        hold.take(2);
                    }
                    2 => hold.give(2),
                    3 => {
                        hold.finish(1, true);
                    }
                    _ => hold.give(3),
                }
                assert_eq!(hold.who.name(), expected.name());
            }
        }
    }

    #[test]
    fn a_lost_stream_can_reclaim_the_screen_for_thirty_seconds() {
        let now = Instant::now();
        let mut hold = Hold::default();
        hold.take(1);
        hold.lost(1, now);
        hold.connected(2, now + Duration::from_secs(29));
        hold.tick(now + Duration::from_secs(40));
        assert!(hold.who == Holder::Person(2));
        assert_eq!(hold.begin(3), Err(BUSY));
        hold.lost(2, now + Duration::from_secs(41));
        hold.tick(now + Duration::from_secs(71));
        assert!(hold.who == Holder::Nobody);
        assert_eq!(hold.begin(3), Ok(AGAIN));
        hold.finish(3, true);
        assert_eq!(hold.begin(4), Ok(OTHER));
    }
}
