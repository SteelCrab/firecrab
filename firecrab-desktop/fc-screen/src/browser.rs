use std::io;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub struct Opening {
    command: Option<Command>,
    child: Option<Child>,
    deadline: Instant,
    next: Instant,
}

impl Opening {
    pub fn start(
        mut command: Command,
        address: &str,
        running: bool,
    ) -> io::Result<(Self, Option<Child>)> {
        let (command, first) = if running {
            command.args(["--new-tab", address]);
            (Some(command), None)
        } else {
            (None, Some(command.arg(address).spawn()?))
        };
        let now = Instant::now();
        Ok((
            Self {
                command,
                child: None,
                deadline: now + Duration::from_secs(35),
                next: now,
            },
            first,
        ))
    }

    pub fn poll(&mut self, ready: impl FnOnce() -> io::Result<bool>) -> io::Result<bool> {
        let now = Instant::now();
        if now >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Firefox did not accept the address.",
            ));
        }
        if let Some(child) = &mut self.child {
            let Some(status) = child.try_wait()? else {
                return Ok(false);
            };
            self.child = None;
            if !status.success() {
                return Err(io::Error::other("Firefox did not accept the address."));
            }
            return Ok(true);
        }
        if now >= self.next {
            self.next = now + Duration::from_millis(50);
            if ready()? {
                let Some(mut command) = self.command.take() else {
                    return Ok(true);
                };
                self.child = Some(command.spawn()?);
            }
        }
        Ok(false)
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn firefox_must_accept_the_new_tab_before_the_tool_succeeds() {
        for (status, ok) in [(0, true), (1, false)] {
            let mut command = Command::new("sh");
            let script = format!(
                r#"test "$1" = --new-tab && test "$2" = http://localhost/ || exit 2; exit {status}"#
            );
            command.args(["-c", &script, "test"]);
            let (mut open, child) = Opening::start(command, "http://localhost/", true).unwrap();
            assert!(child.is_none());
            assert!(!open.poll(|| Ok(true)).unwrap());
            open.child.as_mut().unwrap().wait().unwrap();
            assert_eq!(open.poll(|| panic!()).is_ok(), ok);
        }
    }

    #[test]
    fn the_first_launch_gets_just_the_address_and_waits_for_the_window() {
        for address in ["http://localhost/", "about:blank"] {
            let mut command = Command::new("sh");
            command.args(["-c", r#"test "$#" = 1 && test "$1" = "$0""#, address]);
            let (mut open, child) = Opening::start(command, address, false).unwrap();
            assert!(child.unwrap().wait().unwrap().success());
            assert!(!open.poll(|| Ok(false)).unwrap());
            open.next = Instant::now();
            assert!(open.poll(|| Ok(true)).unwrap());
            assert!(open.child.is_none());
        }
        let (mut open, child) =
            Opening::start(Command::new("false"), "http://localhost/", false).unwrap();
        assert!(!child.unwrap().wait().unwrap().success());
        assert!(
            open.poll(|| Err(io::Error::other("Browser exited.")))
                .is_err()
        );
    }
}
