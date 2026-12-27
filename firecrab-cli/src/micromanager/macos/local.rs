//! The local Firecrab service of this Mac: find its API and start it only
//! when it is off. A running management VM is never restarted.
use std::fs::{self, File};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use fs2::FileExt;

use super::super::{controller, dev::instance, report, resource};
pub(crate) use super::Error;
use super::daemon;
use super::lifecycle::Layout;

/// The longest wait for a VM that boots, or for a lease while the VM runs.
const BOOT_WAIT: Duration = Duration::from_secs(120);
/// How long "off" must hold when launchd has no job loaded. Another terminal
/// may be between the stop and the start of `firecrab service restart`.
const SETTLE_UNLOADED: Duration = Duration::from_secs(2);
/// How long "off" must hold while the job is loaded: with KeepAlive, launchd
/// starts the wrapper again after its ThrottleInterval of 5 seconds.
const SETTLE_LOADED: Duration = Duration::from_secs(12);
/// How long a failed lease is retried when no VM runs, before a start.
const HOLD_RETRY: Duration = Duration::from_secs(5);
const LOOK_INTERVAL: Duration = Duration::from_secs(1);
const PROGRESS_INTERVAL: Duration = Duration::from_secs(10);
/// Serializes terminals that start the service at the same time.
const START_LOCK: &str = "runtime/shell-start.lock";

/// The local API, ready for requests.
pub(crate) struct Local {
    pub home: PathBuf,
    pub api: String,
    /// Keeps the automatic stop away while this value lives.
    _lease: Option<TcpStream>,
}

/// What one look at the service found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Ready,
    /// The management VM is alive but the API does not answer yet.
    Booting,
    Off {
        loaded: bool,
    },
}

/// Time for the waits, so that tests do not sleep.
trait Clock {
    fn now(&self) -> Duration;
    fn pause(&self, duration: Duration);
}

struct RealClock(Instant);

impl Clock for RealClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn pause(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

/// The managed home of this process.
pub(crate) fn home() -> Result<PathBuf, Error> {
    Ok(Layout::from_process_env()?.managed_home)
}

/// The API of the managed home. Never the installed default: a development
/// instance has its own port.
pub(crate) fn api_base(home: &Path) -> Result<String, Error> {
    if let Some(base) = controller::local_api_base(home)? {
        return Ok(base);
    }
    instance::api_url(home)
        .map_err(|source| super::super::dev::io_error("read development API port", source).into())
}

/// Makes sure the local service runs, and starts it only when it is off.
pub(crate) fn ensure_running() -> Result<Local, Error> {
    let layout = Layout::from_process_env()?;
    let home = layout.managed_home.clone();
    let lock = home.join(START_LOCK);
    let clock = RealClock(Instant::now());
    // Not `controller::configured`: opening a shell must not apply saved
    // settings; `firecrab service start` does that.
    let lease = if controller::active(&home) {
        Some(wake(
            || lock_exclusive(&lock),
            &clock,
            || Ok(controller::hold(&home)?),
            home.join("runtime/manual-stop").exists(),
            || Ok(daemon::vm_running(&layout)?),
            || Ok(controller::start(&home)?),
        )?)
    } else {
        bring_up(&lock, &clock, || look(&layout), || start(&layout))?;
        None
    };
    Ok(Local {
        api: api_base(&home)?,
        home,
        _lease: lease,
    })
}

/// The memory of the management VM in MiB: what it runs with now, or else
/// what is saved for its next start.
pub(crate) fn allocated_memory_mib(home: &Path) -> Option<u32> {
    memory_mib(resource::Platform::native(), home)
}

fn memory_mib(platform: resource::Platform, home: &Path) -> Option<u32> {
    let status = platform.status(home).ok()?;
    let resources = status.current.unwrap_or(status.settings);
    u32::try_from(resources.memory_mib).ok()
}

/// The login name of the Mac user.
pub(crate) fn user_name() -> Option<String> {
    let output = Command::new("/usr/bin/id").arg("-un").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Starts the service only when "off" holds for its settle time, because
/// someone else may be starting it. Waits for a VM that boots.
fn bring_up(
    lock: &Path,
    clock: &impl Clock,
    mut look: impl FnMut() -> Result<Probe, Error>,
    start: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    // The usual case: one look at the status, no lock.
    if look()? == Probe::Ready {
        return Ok(());
    }
    let _lock = lock_exclusive(lock)?;
    let began = clock.now();
    // When the current run of "off" looks began, and how long it must last.
    let mut off: Option<(Duration, Duration)> = None;
    let mut next_report = Duration::ZERO;
    loop {
        let probe = look()?;
        let elapsed = clock.now() - began;
        let what = match probe {
            Probe::Ready => return Ok(()),
            Probe::Booting => {
                off = None;
                "the management VM is starting"
            }
            Probe::Off { loaded } => {
                let (since, settle) = off.get_or_insert((elapsed, Duration::ZERO));
                *settle = (*settle).max(if loaded {
                    SETTLE_LOADED
                } else {
                    SETTLE_UNLOADED
                });
                if elapsed - *since >= *settle {
                    return start();
                }
                "the management VM is off; checking that it stays off"
            }
        };
        if elapsed >= BOOT_WAIT {
            return Err(match probe {
                Probe::Booting => Error::ApiSilent(BOOT_WAIT.as_secs()),
                _ => daemon::Error::ReadyTimeout(BOOT_WAIT.as_secs()).into(),
            });
        }
        progress(&mut next_report, elapsed, what);
        clock.pause(LOOK_INTERVAL);
    }
}

/// A controller in sleep mode wakes on a lease. `controller::start` can
/// reinstall the controller and stop a live VM, so it runs only after
/// `firecrab service stop`, or when no VM has run for `HOLD_RETRY` and the
/// lease keeps failing. `lock` serializes the terminals that may start it.
fn wake<L, G>(
    mut lock: impl FnMut() -> Result<G, Error>,
    clock: &impl Clock,
    mut hold: impl FnMut() -> Result<L, Error>,
    stopped_by_hand: bool,
    mut vm_alive: impl FnMut() -> Result<bool, Error>,
    start: impl FnOnce() -> Result<(), Error>,
) -> Result<L, Error> {
    // `hold` blocks for the whole wake, so say it before.
    if !stopped_by_hand && let Some(line) = wake_notice(vm_alive()) {
        report!("{line}");
    }
    let mut last = match hold() {
        Ok(lease) => return Ok(lease),
        Err(error) => error,
    };
    let began = clock.now();
    let mut dead_since: Option<Duration> = None;
    let mut next_report = Duration::ZERO;
    loop {
        if !stopped_by_hand {
            loop {
                let elapsed = clock.now() - began;
                if vm_alive()? {
                    dead_since = None;
                    if elapsed >= BOOT_WAIT {
                        return Err(last);
                    }
                } else if elapsed - *dead_since.get_or_insert(elapsed) >= HOLD_RETRY {
                    break;
                }
                progress(&mut next_report, elapsed, "waking the management VM");
                clock.pause(LOOK_INTERVAL);
                last = match hold() {
                    Ok(lease) => return Ok(lease),
                    Err(error) => error,
                };
            }
        }
        let guard = lock()?;
        // Another terminal may have started it while we waited for the lock.
        last = match hold() {
            Ok(lease) => return Ok(lease),
            Err(error) => error,
        };
        if !stopped_by_hand && vm_alive()? {
            if clock.now() - began >= BOOT_WAIT {
                return Err(last);
            }
            drop(guard);
            dead_since = None;
            continue;
        }
        report!("{START_NOTICE}");
        start()?;
        return hold();
    }
}

const START_NOTICE: &str = "[WAIT] starting the management VM (this can take a minute)";

/// The line before the first lease: only when the VM sleeps. A failed look
/// must not keep the lease from being tried.
fn wake_notice(vm_alive: Result<bool, Error>) -> Option<&'static str> {
    match vm_alive {
        Ok(false) => Some("[WAIT] waking the management VM (this can take a minute)"),
        Ok(true) | Err(_) => None,
    }
}

/// A `[WAIT]` line at once, then one about every 10 seconds.
fn progress(next_report: &mut Duration, elapsed: Duration, what: &str) {
    if elapsed >= *next_report {
        report!(
            "[WAIT] {what}: {}s/{}s",
            elapsed.as_secs(),
            BOOT_WAIT.as_secs()
        );
        *next_report = elapsed + PROGRESS_INTERVAL;
    }
}

fn look(layout: &Layout) -> Result<Probe, Error> {
    let status = daemon::status(layout)?;
    if status.success() {
        return Ok(Probe::Ready);
    }
    daemon::require_installed(&daemon::paths(layout)?)?;
    Ok(classify(&status, daemon::vm_running(layout)?))
}

/// `Booting` means a VM is alive: `daemon::start` would stop it.
fn classify(status: &daemon::Status, vm_alive: bool) -> Probe {
    if status.success() {
        Probe::Ready
    } else if vm_alive {
        Probe::Booting
    } else {
        Probe::Off {
            loaded: status.loaded,
        }
    }
}

fn start(layout: &Layout) -> Result<(), Error> {
    let status = super::start_service(layout)?;
    if status.success() {
        return Ok(());
    }
    Err(Error::NotReady {
        loaded: status.loaded,
        ready: status.ready,
        api: status.api_reachable,
    })
}

/// Blocks until no other terminal starts the service.
fn lock_exclusive(path: &Path) -> Result<File, Error> {
    let io_error = |source| super::super::dev::io_error("lock the service start", source);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(io_error)?;
    if file.try_lock_exclusive().is_err() {
        report!("[WAIT] another terminal is starting the service");
        file.lock_exclusive().map_err(io_error)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::{Arc, Barrier, Mutex};

    const CHILD: &str = "FIRECRAB_TEST_LOCAL_CHILD";
    const OFF: Probe = Probe::Off { loaded: false };
    const OFF_LOADED: Probe = Probe::Off { loaded: true };

    /// Time moves only when the code under test pauses.
    #[derive(Default)]
    struct FakeClock(Cell<Duration>);

    impl Clock for FakeClock {
        fn now(&self) -> Duration {
            self.0.get()
        }

        fn pause(&self, duration: Duration) {
            self.0.set(self.0.get() + duration);
        }
    }

    fn lock_in(directory: &tempfile::TempDir) -> PathBuf {
        directory.path().join("shell-start.lock")
    }

    /// Runs `bring_up` with looks that follow `script` (the last one repeats).
    /// Gives the result and the times at which `start` was called.
    fn run_bring_up(script: &[Probe]) -> (Result<(), Error>, Vec<Duration>, usize) {
        let directory = tempfile::tempdir().unwrap();
        let clock = FakeClock::default();
        let looks = Cell::new(0);
        let starts = RefCell::new(Vec::new());
        let result = bring_up(
            &lock_in(&directory),
            &clock,
            || {
                let index = looks.get().min(script.len() - 1);
                looks.set(looks.get() + 1);
                Ok(script[index])
            },
            || {
                starts.borrow_mut().push(clock.now());
                Ok(())
            },
        );
        (result, starts.into_inner(), looks.get())
    }

    #[test]
    fn a_running_service_is_left_alone() {
        let (result, starts, looks) = run_bring_up(&[Probe::Ready]);
        result.unwrap();
        assert_eq!((starts.len(), looks), (0, 1));
    }

    #[test]
    fn a_service_that_is_still_booting_is_waited_for_not_restarted() {
        let (result, starts, _) =
            run_bring_up(&[Probe::Booting, Probe::Booting, Probe::Booting, Probe::Ready]);
        result.unwrap();
        assert!(starts.is_empty());
    }

    #[test]
    fn a_vm_that_comes_back_after_the_wait_is_not_started() {
        // The VM dies while we wait; launchd brings it back 5 s later.
        let mut script = vec![Probe::Booting, Probe::Booting];
        script.extend([OFF_LOADED; 6]);
        script.extend([Probe::Booting, Probe::Ready]);
        let (result, starts, _) = run_bring_up(&script);
        result.unwrap();
        assert!(starts.is_empty());
    }

    #[test]
    fn a_loaded_job_whose_vm_is_gone_is_started_after_its_settle_time() {
        let (result, starts, _) = run_bring_up(&[OFF_LOADED]);
        result.unwrap();
        assert_eq!(starts, [SETTLE_LOADED]);
    }

    #[test]
    fn an_unloaded_service_is_started_after_a_short_settle_time() {
        let (result, starts, _) = run_bring_up(&[OFF]);
        result.unwrap();
        assert_eq!(starts, [SETTLE_UNLOADED]);
    }

    #[test]
    fn a_job_that_is_loaded_while_we_look_gets_the_longer_settle_time() {
        // `firecrab service restart` in another terminal loads the job again.
        let (result, starts, _) = run_bring_up(&[OFF, OFF, OFF_LOADED]);
        result.unwrap();
        assert_eq!(starts, [SETTLE_LOADED]);
    }

    #[test]
    fn a_vm_whose_api_never_answers_names_the_debug_command() {
        let (result, starts, _) = run_bring_up(&[Probe::Booting]);
        let error = result.unwrap_err();
        assert!(matches!(error, Error::ApiSilent(120)), "{error}");
        assert!(
            error.to_string().contains("firecrab service debug --logs"),
            "{error}"
        );
        assert!(starts.is_empty());
    }

    #[test]
    fn a_stopped_service_is_started_once_by_two_terminals() {
        let directory = tempfile::tempdir().unwrap();
        let lock = lock_in(&directory);
        let state = Arc::new(Mutex::new(OFF));
        let starts = Arc::new(Mutex::new(0));
        // Both terminals see the service off before either one starts it.
        let both_looked = Arc::new(Barrier::new(2));
        let terminals: Vec<_> = (0..2)
            .map(|_| {
                let (lock, state, starts, both_looked) = (
                    lock.clone(),
                    Arc::clone(&state),
                    Arc::clone(&starts),
                    Arc::clone(&both_looked),
                );
                thread::spawn(move || {
                    let mut first = true;
                    bring_up(
                        &lock,
                        &FakeClock::default(),
                        || {
                            let seen = *state.lock().unwrap();
                            if std::mem::take(&mut first) {
                                both_looked.wait();
                            }
                            Ok(seen)
                        },
                        || {
                            *starts.lock().unwrap() += 1;
                            *state.lock().unwrap() = Probe::Ready;
                            Ok(())
                        },
                    )
                    .unwrap();
                })
            })
            .collect();
        for terminal in terminals {
            terminal.join().unwrap();
        }
        assert_eq!(*starts.lock().unwrap(), 1);
    }

    fn status(loaded: bool, ready: bool, api_reachable: bool) -> daemon::Status {
        daemon::Status {
            loaded,
            ready,
            api_reachable,
            detail: None,
        }
    }

    #[test]
    fn looks_are_read_from_the_status_and_the_vm_lock() {
        assert_eq!(classify(&status(true, false, false), false), OFF_LOADED);
        assert_eq!(classify(&status(false, false, false), false), OFF);
        assert_eq!(classify(&status(true, true, false), true), Probe::Booting);
        assert_eq!(classify(&status(false, false, false), true), Probe::Booting);
        assert_eq!(classify(&status(true, true, true), true), Probe::Ready);
    }

    /// Runs `wake`. The VM is alive while `vm_alive(now)` says so. `hold`
    /// works after a start, or from its call number `hold_works_from_call`
    /// on. Gives the result, the calls, and the times of the starts.
    fn run_wake(
        stopped_by_hand: bool,
        vm_alive: impl Fn(Duration) -> bool,
        hold_works_from_call: Option<usize>,
    ) -> (
        Result<&'static str, Error>,
        Vec<&'static str>,
        Vec<Duration>,
    ) {
        let clock = FakeClock::default();
        let calls = RefCell::new(Vec::new());
        let starts = RefCell::new(Vec::new());
        let held = Cell::new(false);
        let result = wake(
            || take(&held),
            &clock,
            || {
                calls.borrow_mut().push("hold");
                let call = calls.borrow().iter().filter(|c| **c == "hold").count();
                if !starts.borrow().is_empty()
                    || hold_works_from_call.is_some_and(|from| call >= from)
                {
                    Ok("lease")
                } else {
                    Err(tunnel_error())
                }
            },
            stopped_by_hand,
            || Ok(vm_alive(clock.now())),
            || {
                calls.borrow_mut().push("start");
                starts.borrow_mut().push(clock.now());
                Ok(())
            },
        );
        (result, calls.into_inner(), starts.into_inner())
    }

    const NO_VM: fn(Duration) -> bool = |_| false;

    #[test]
    fn a_service_in_sleep_mode_wakes_on_the_lease() {
        let (result, calls, _) = run_wake(false, NO_VM, Some(1));
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(calls, ["hold"]);
    }

    #[test]
    fn a_failed_lease_while_the_vm_runs_is_returned_without_a_start() {
        let (result, calls, starts) = run_wake(false, |_| true, None);
        let error = result.unwrap_err();
        assert!(error.to_string().contains("tunnel reconnects"), "{error}");
        assert!(starts.is_empty(), "{calls:?}");
        assert!(calls.len() > BOOT_WAIT.as_secs() as usize, "{calls:?}");
    }

    #[test]
    fn a_lease_that_comes_back_soon_needs_no_start() {
        let (result, calls, _) = run_wake(false, NO_VM, Some(3));
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(calls, ["hold", "hold", "hold"]);
    }

    #[test]
    fn a_service_off_without_a_vm_is_started_after_the_grace_period() {
        let (result, calls, starts) = run_wake(false, NO_VM, None);
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(starts, [HOLD_RETRY]);
        assert_eq!(calls[calls.len() - 2..], ["start", "hold"]);
    }

    #[test]
    fn the_grace_period_counts_from_when_the_vm_died() {
        let died = Duration::from_secs(10);
        let (result, _, starts) = run_wake(false, |now| now < died, None);
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(starts, [died + HOLD_RETRY]);
    }

    /// A fake start lock: `held` is true while `wake` holds it.
    struct Held<'a>(&'a Cell<bool>);

    impl Drop for Held<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    fn take(held: &Cell<bool>) -> Result<Held<'_>, Error> {
        held.set(true);
        Ok(Held(held))
    }

    fn tunnel_error() -> Error {
        controller::Error::Native("the API tunnel reconnects".into()).into()
    }

    /// Runs `wake` where the VM is dead in the retries and alive at the look
    /// under the lock. `hold` works once the lock was taken and let go, if
    /// `hold_works_after_the_lock`. Gives the result, whether `start` ran,
    /// and the time at the end.
    fn run_wake_alive_under_the_lock(
        hold_works_after_the_lock: bool,
    ) -> (Result<&'static str, Error>, bool, Duration) {
        let clock = FakeClock::default();
        let held = Cell::new(false);
        let locks = Cell::new(0);
        let started = Cell::new(false);
        let result = wake(
            || {
                locks.set(locks.get() + 1);
                take(&held)
            },
            &clock,
            || {
                if hold_works_after_the_lock && locks.get() > 0 && !held.get() {
                    Ok("lease")
                } else {
                    Err(tunnel_error())
                }
            },
            false,
            || Ok(held.get()),
            || {
                started.set(true);
                Ok(())
            },
        );
        (result, started.get(), clock.now())
    }

    #[test]
    fn a_vm_that_is_alive_under_the_lock_is_not_started() {
        let (result, started, _) = run_wake_alive_under_the_lock(true);
        assert_eq!(result.unwrap(), "lease");
        assert!(!started);
    }

    #[test]
    fn a_vm_that_is_alive_under_the_lock_without_a_lease_ends_at_the_limit() {
        let (result, started, ended) = run_wake_alive_under_the_lock(false);
        let error = result.unwrap_err();
        assert!(error.to_string().contains("tunnel reconnects"), "{error}");
        assert!(!started);
        assert!(
            ended >= BOOT_WAIT && ended < BOOT_WAIT + HOLD_RETRY + LOOK_INTERVAL,
            "{ended:?}"
        );
    }

    #[test]
    fn a_service_stopped_by_hand_is_started_in_sleep_mode() {
        let (result, calls, _) = run_wake(true, NO_VM, None);
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(calls, ["hold", "hold", "start", "hold"]);
    }

    #[test]
    fn a_service_another_terminal_started_is_not_started_again() {
        // The second `hold` comes after the lock: the other terminal is done.
        let (result, calls, _) = run_wake(true, NO_VM, Some(2));
        assert_eq!(result.unwrap(), "lease");
        assert_eq!(calls, ["hold", "hold"]);
    }

    #[test]
    fn only_a_sleeping_vm_is_announced_before_the_lease() {
        assert!(wake_notice(Ok(false)).is_some_and(|line| line.contains("waking")));
        assert_eq!(wake_notice(Ok(true)), None);
        let error = controller::Error::Native("lock unreadable".into()).into();
        assert_eq!(wake_notice(Err(error)), None);
    }

    /// Runs one test of this module again in a new process, with the
    /// managed home and install folder set to `root`. `ensure_running` and
    /// `recovery_hint` read them from the environment.
    fn run_child(test: &str, root: &Path, home: &Path) -> std::process::Output {
        Command::new(std::env::current_exe().unwrap())
            .args([
                &format!("micromanager::macos::local::tests::{test}"),
                "--exact",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HOME", root)
            .env("FIRECRAB_INSTALL_DIR", root.join("bin"))
            .env("FIRECRAB_MICROMANAGER_HOME", home)
            .env_remove("FIRECRAB_MICROMANAGER_HELPER")
            .env_remove("FIRECRAB_DEV_INSTANCE_ID")
            .output()
            .unwrap()
    }

    /// A loopback port that nothing listens on.
    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    #[test]
    fn a_missing_installation_names_the_install_command() {
        if std::env::var_os(CHILD).is_some() {
            let error = ensure_running().err().expect("nothing is installed");
            assert!(
                matches!(error, Error::Daemon(daemon::Error::NotInstalled(_))),
                "{error}"
            );
            assert_eq!(error.recovery_hint(), Some(super::super::INSTALL_HINT));
            return;
        }
        // A development instance has its own launchd label and API port, so
        // the child never looks at the installed service of this Mac.
        let root = tempfile::tempdir().unwrap();
        let state =
            instance::test_instance(root.path(), "0123456789abcdef", free_port(), free_port());
        let output = run_child(
            "a_missing_installation_names_the_install_command",
            root.path(),
            &state.managed_home,
        );
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn a_development_instance_uses_its_own_port() {
        let root = tempfile::tempdir().unwrap();
        let state = instance::test_instance(root.path(), "0123456789abcdef", 31519, 31520);
        assert_eq!(
            api_base(&state.managed_home).unwrap(),
            "http://127.0.0.1:31519"
        );
    }

    #[test]
    fn a_controlled_home_uses_the_controller_port() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join("runtime")).unwrap();
        fs::write(home.path().join("runtime/controlled"), "1\n").unwrap();
        fs::write(home.path().join("runtime/controller-port"), "5524").unwrap();
        assert_eq!(api_base(home.path()).unwrap(), "http://127.0.0.1:5524");
    }

    #[test]
    fn the_running_memory_comes_before_the_saved_memory() {
        let home = tempfile::tempdir().unwrap();
        let resources = |memory_mib| {
            serde_json::json!({
                "cpu": 2,
                "memoryMib": memory_mib,
                "diskGib": 64,
                "networkMode": "nat",
                "networkInterface": null,
            })
        };
        fs::write(
            home.path().join("resources.json"),
            resources(6144).to_string(),
        )
        .unwrap();
        // The installed helper reports the capacity; a test must not run it.
        let platform = resource::Platform {
            capacity: |_| {
                Ok(firecrab_api_types::ManagerHostCapacity {
                    cpu: 8,
                    memory_mib: 16384,
                    disk_available_gib: 100,
                    network_interfaces: Vec::new(),
                    network_modes: Vec::new(),
                })
            },
            ..resource::Platform::native()
        };
        assert_eq!(memory_mib(platform, home.path()), Some(6144));
        fs::create_dir_all(home.path().join("runtime")).unwrap();
        fs::write(
            home.path().join("runtime/resources-active.json"),
            resources(8000).to_string(),
        )
        .unwrap();
        assert_eq!(memory_mib(platform, home.path()), Some(8000));
    }

    #[test]
    fn the_user_name_is_the_login_name() {
        let name = user_name().expect("id -un names the user");
        assert!(!name.is_empty() && !name.contains('\n'), "{name:?}");
    }

    /// The check on a real Mac. Run it only with a development instance of
    /// a test management VM, never with the installed one:
    ///
    /// ```text
    /// FIRECRAB_MICROMANAGER_HOME=<dev-instances/ID/micromanager> \
    ///   cargo test -p firecrab-cli --locked -- --ignored --exact \
    ///   micromanager::macos::local::tests::a_running_test_service_keeps_its_vm
    /// ```
    #[test]
    #[ignore = "boots or uses a real management VM"]
    fn a_running_test_service_keeps_its_vm() {
        let home = Layout::from_process_env().unwrap().managed_home;
        assert!(
            std::env::var_os("FIRECRAB_MICROMANAGER_HOME").is_some()
                && instance::load(&home).unwrap().is_some(),
            "set FIRECRAB_MICROMANAGER_HOME to a development instance"
        );
        let first = ensure_running().unwrap();
        let vm = fs::read_to_string(home.join("runtime/vm-process")).unwrap();
        let second = ensure_running().unwrap();
        assert_eq!(
            fs::read_to_string(home.join("runtime/vm-process")).unwrap(),
            vm
        );
        assert_eq!(first.api, second.api);
        eprintln!("API {} with {}", second.api, vm.trim());
    }
}
