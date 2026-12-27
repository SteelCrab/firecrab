#!/usr/bin/env python3
"""QA SH8: `firecrab shell` from end to end on a Mac, with real sandboxes.

It creates the sandboxes qa-shell-<pid> and qa-shell-<pid>-two and deletes them.
It also stops the Firecrab service, which stops every sandbox of that home, and
blocks DNS in the management VM for a moment. So it runs only on a home of its
own: FIRECRAB_MICROMANAGER_HOME, with FIRECRAB_API set to the API of that home.
"""

import argparse
import fcntl
import http.client
import json
import os
from pathlib import Path
import re
import select
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import time
import traceback
import urllib.request
import uuid

API = os.environ.get("FIRECRAB_API", "").rstrip("/")
# Hosts with slow guests (a nested lab) scale every limit.
WAIT_FACTOR = int(os.environ.get("FIRECRAB_QA_WAIT_FACTOR", "1"))
GUEST_CHECKS = Path(__file__).resolve().with_name("ci-qa-shell.py")
# Each start of a VM writes it; `firecrab shell` takes a VM without it for one of an older Firecrab.
GUEST_FILES = "/etc/firecrab/guest-files"
# `daemon::start` prints it once for each start of the management VM.
START_LINE = "[START] load the launchd service and boot the management VM"
SIGNALS = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


def fail(case, detail):
    sys.exit(f"FAILED {case}: {detail}")


def require(condition, case, detail):
    if not condition:
        fail(case, detail)


def tell(line, stream=None):
    """Prints `line`. Returns False when nobody can read it, because the pipe or
    the terminal is closed. What follows on that stream then goes nowhere: neither
    a later print nor the end of Python fails on it.
    """
    stream = stream or sys.stdout
    try:
        print(line, file=stream, flush=True)
        return True
    except OSError:
        with open(os.devnull, "w") as nowhere:
            os.dup2(nowhere.fileno(), stream.fileno())
        return False


def passed(line):
    # A result that nobody can read is a failure.
    require(tell(f"PASS {line}"), "SH8", "the output is closed")


def wait_until(condition, seconds):
    deadline = time.monotonic() + seconds * WAIT_FACTOR
    while not condition():
        if time.monotonic() > deadline:
            return False
        time.sleep(0.2)
    return True


def get(path):
    # Never through a proxy: this is the API of this Mac.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"{API}{path}", timeout=30) as response:
        return json.loads(response.read())


def api_answers():
    try:
        get("/api/host")
        return True
    except OSError:
        return False


def signal_group(group, number):
    try:
        os.killpg(group, number)
    except (ProcessLookupError, PermissionError):
        pass  # macOS gives PermissionError for a group with only finished processes.


def group_members(group):
    listing = subprocess.run(["/bin/ps", "-A", "-o", "pgid=,state=,command="],
                             capture_output=True, text=True, check=True, timeout=10).stdout
    rows = (line.split(None, 2) for line in listing.splitlines())
    return [row[2] for row in rows if row[0] == str(group) and not row[1].startswith("Z")]


class Command:
    """A program in a process group of its own, which ends with the `with` block.

    Its output goes to files: a program that it leaves behind cannot keep this
    script waiting.
    """

    def __init__(self, args, group=0, **streams):
        self.args = [str(arg) for arg in args]
        self.output, self.errors = tempfile.TemporaryFile(), tempfile.TemporaryFile()
        options = {"stdin": subprocess.DEVNULL, "stdout": self.output, "stderr": self.errors, **streams}
        self.began = time.monotonic()
        # A new group in this session. INT has its default action in the child,
        # because this script handles it (see `main`).
        self.process = subprocess.Popen(self.args, preexec_fn=lambda: os.setpgid(0, group), **options)
        self.group = group or self.process.pid

    def __enter__(self):
        return self

    def __exit__(self, failure, *_):
        if failure:
            calm()  # An interrupt now must not take the place of the first failure.
        try:
            if self.process.poll() is None:
                # Give it the time to remove what it made, then end it.
                signal_group(self.group, signal.SIGINT)
                try:
                    self.process.wait(10)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            signal_group(self.group, signal.SIGKILL)
            self.process.wait()
            self.output.close()
            self.errors.close()

    def text(self, stream):
        stream.seek(0)
        return stream.read().decode(errors="replace")

    def finish(self, limit, since=None):
        """Waits at most `limit` seconds, counted from `since` or from the start."""
        deadline = (since or self.began) + limit * WAIT_FACTOR
        try:
            code = self.process.wait(max(0.1, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            fail("SH8", f"{self.args} did not end within {limit * WAIT_FACTOR} s: "
                       f"{self.text(self.errors)[-2000:]}")
        return Done(self.args, code, self.text(self.output), self.text(self.errors),
                    time.monotonic() - self.began)


class Done:
    def __init__(self, args, code, stdout, stderr, seconds):
        self.args, self.code, self.stdout, self.stderr, self.seconds = args, code, stdout, stderr, seconds

    def expect(self, code=0, stdout=None):
        said = f"{self.args}\nstdout: {self.stdout[-2000:]!r}\nstderr: {self.stderr[-2000:]}"
        require(self.code == code, "SH8", f"exit code {self.code}, expected {code}: {said}")
        require(stdout is None or self.stdout == stdout, "SH8", f"stdout is not {stdout!r}: {said}")
        return self


def run(args, limit=60, **streams):
    with Command(args, **streams) as command:
        return command.finish(limit)


def terminal_text(raw):
    """What a person reads: no colors, no window titles, one kind of line end."""
    text = raw.decode(errors="replace")
    text = re.sub(r"\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b.", "", text)
    return text.replace("\r", "\n")


def read_terminal(terminal):
    if not select.select([terminal], [], [], 0.1)[0]:
        return b""
    try:
        return os.read(terminal, 65536)
    except OSError:
        return b""


def expect_on_terminal(terminal, pattern, limit):
    raw = bytearray()

    def shown():
        raw.extend(read_terminal(terminal))
        return re.search(pattern, terminal_text(raw), re.MULTILINE)

    require(wait_until(shown, limit), "SH8",
            f"the terminal did not show {pattern!r} within {limit * WAIT_FACTOR} s: {terminal_text(raw)[-2000:]!r}")


class QA:
    def __init__(self, cli, home):
        self.cli, self.home = cli, home
        self.name = f"qa-shell-{os.getpid()}"
        self.second = f"{self.name}-two"
        # What the cleanup has to take back.
        self.service_stopped = False
        self.dns_table = None

    def shell_args(self, *args):
        return [self.cli, "shell", *args]

    def shell(self, *args, limit=60):
        return run(self.shell_args(*args), limit)

    def sandbox(self, *command):
        """One command in the first sandbox."""
        return self.shell(self.name, "--", *command)

    def vm(self, *args):
        # `--api`, because `vm` commands otherwise use a saved current host.
        run([self.cli, "vm", *args, "--api", API], limit=90).expect()

    def vms_named(self, name):
        return [vm for vm in get("/api/vms") if vm["name"] == name]

    def only_vm(self, name):
        vms = self.vms_named(name)
        require(len(vms) == 1, "SH8", f"{len(vms)} VMs are named {name}, expected one")
        return vms[0]

    def stop_vm(self, vm_id):
        self.vm("stop", vm_id)
        require(wait_until(lambda: get(f"/api/vms/{vm_id}")["state"] == "stopped", 60),
                "SH8", f"VM {vm_id} did not stop")

    def manager_address(self):
        """Read again each time: a restart of the management VM can change it."""
        marker = (self.home / "runtime/manager-ready").read_text()
        address = re.search(r"^ip=(.+)$", marker, re.MULTILINE)
        require(address, "SH8", "the management VM has no address")
        return address[1]

    def manager(self, command, stdin=None):
        """Runs `command` in the management VM."""
        runtime = self.home / "runtime"
        with tempfile.TemporaryFile() as script:
            script.write((stdin or "").encode())
            script.seek(0)
            return run([
                "/usr/bin/ssh", "-i", runtime / "manager_ed25519",
                "-o", "BatchMode=yes",
                "-o", "ConnectTimeout=5",
                "-o", "StrictHostKeyChecking=accept-new",
                # Quoted: ssh splits the value at the spaces of "Application Support".
                "-o", f'UserKnownHostsFile="{runtime / "known_hosts"}"',
                f"root@{self.manager_address()}", command,
            ], limit=30, stdin=script).expect().stdout

    def memory(self):
        """A short management VM makes every start slower, so times come with this."""
        free = re.search(r"^MemAvailable:\s+(\d+)", self.manager("cat /proc/meminfo"), re.MULTILINE)
        return f"management VM: {int(free[1]) // 1024} MiB available"

    def within(self, seconds, goal, what):
        """Fails when `seconds` is over the limit. Returns what goes beside the time."""
        if seconds <= goal * WAIT_FACTOR:
            return self.memory()
        try:
            memory = self.memory()
        except (Exception, SystemExit) as error:  # The time must still be reported.
            memory = f"management VM memory not read: {error}"
        fail("SH8", f"{what} took {seconds:.1f} s, the limit is {goal * WAIT_FACTOR} s ({memory})")

    def guest_environment(self):
        """What `ci-qa-shell.py` needs to reach a sandbox."""
        return {
            **os.environ,
            "FIRECRAB_API": API,
            "FIRECRAB_QA_MANAGER_HOST": self.manager_address(),
            "FIRECRAB_QA_MANAGER_KEY": str(self.home / "runtime/manager_ed25519"),
            "FIRECRAB_QA_REQUIRE_LIVE_GUEST": "1",
        }

    def check_new_sandbox(self):
        done = self.shell(self.name, "--distro", "ubuntu", "--yes", "--", "printf", "x", limit=180)
        done.expect(stdout="x")
        memory = self.within(done.seconds, 120, "a new sandbox")
        passed(f"SH8 new sandbox: `printf x` gave x after {done.seconds:.1f} s; {memory}")

    def check_exit_code(self):
        self.sandbox("sh", "-c", "exit 7").expect(code=7)
        passed("SH8 exit code 7 comes back")

    def check_guest(self):
        user = self.sandbox("id", "-un").expect().stdout.strip()
        done = run([sys.executable, GUEST_CHECKS, self.only_vm(self.name)["id"], "--account", user],
                   limit=300, env=self.guest_environment())
        read = tell(done.stdout.rstrip())
        done.expect()  # The guest's own failure first: it says more than a closed output.
        require(read, "SH8", "the output is closed")
        passed(f"SH8 guest checks as {user} in {done.seconds:.1f} s")

    def measure(self, what, goal, before=lambda: None):
        """Median time of `-- true`, five times."""
        times = []
        for _ in range(5):
            before()
            times.append(self.shell(self.name, "--", "true", limit=90).expect().seconds)
        median = statistics.median(times)
        shown = " ".join(f"{seconds:.2f}" for seconds in times)
        memory = self.within(median, goal, f"{what} ({shown})")
        passed(f"SH8 {what}: median {median:.2f} s of {shown}; {memory}")

    def check_time_running(self):
        self.measure("running sandbox", 1)

    def check_time_stopped(self):
        vm_id = self.only_vm(self.name)["id"]
        self.measure("stopped sandbox", 10, before=lambda: self.stop_vm(vm_id))

    def running(self, seconds):
        """Whether `sleep <seconds>` runs. The brackets keep pgrep from finding this check."""
        done = self.sandbox("pgrep", "-xf", f"[s]leep {seconds}")
        require(done.code in (0, 1), "SH8", f"pgrep exited with {done.code}: {done.stderr[-2000:]}")
        return done.code == 0

    def interrupt(self, program, seconds, signals, gap, limit):
        """`firecrab shell NAME -- program | cat`, as a script runs it, and Ctrl-C.

        `program` runs `sleep <seconds>`, and firecrab must end with 130. Returns
        its result and the time from the first signal to the end of the last
        process on this Mac.
        """
        args = self.shell_args(self.name, "--", *program)
        with Command(args, stdout=subprocess.PIPE) as client, \
                Command(["cat"], group=client.group, stdin=client.process.stdout) as cat:
            client.process.stdout.close()
            require(wait_until(lambda: self.running(seconds), 15), "SH8",
                    f"{program} did not start: {client.text(client.errors)[-2000:]}")
            sent = time.monotonic()
            for number in range(signals):
                time.sleep(gap if number else 0)
                signal_group(client.group, signal.SIGINT)
            # Its code and its words first: they say more than what is left over.
            done = client.finish(limit, since=sent).expect(code=130)
            cat.finish(limit, since=sent)
            remaining = max(0, limit - (time.monotonic() - sent) / WAIT_FACTOR)
            gone = wait_until(lambda: not group_members(client.group), remaining)
            require(gone, "SH8", f"left on this Mac: {group_members(client.group)}")
            return done, time.monotonic() - sent

    def check_interrupt(self, label, signals, program=None):
        seconds = unique_seconds()
        _, taken = self.interrupt(program(seconds) if program else ["sleep", seconds],
                                  seconds, signals, gap=0.1, limit=5)
        require(not self.running(seconds), "SH8", f"`sleep {seconds}` still runs in the sandbox after {label}")
        passed(f"SH8 {label}: 130 after {taken:.1f} s, nothing left in the sandbox or on this Mac")

    def check_one_interrupt(self):
        self.check_interrupt("one Ctrl-C in a script", 1)

    def check_two_interrupts(self):
        self.check_interrupt("two Ctrl-C in a script", 2)

    def check_three_interrupts(self):
        seconds = unique_seconds()
        program = ["sh", "-c", f'trap "" INT; exec sleep {seconds}']
        done, taken = self.interrupt(program, seconds, 3, gap=0.3, limit=10)
        require(any(line.startswith("Disconnected.") for line in done.stderr.splitlines()),
                "SH8", f"no line starts with `Disconnected.`: {done.stderr[-2000:]}")
        # The documented case: the program may still run there. End it.
        self.sandbox("pkill", "-xf", f"[s]leep {seconds}")
        require(not self.running(seconds), "SH8", f"could not end `sleep {seconds}`")
        passed(f"SH8 three Ctrl-C, program ignores INT: 130 and `Disconnected.` after {taken:.1f} s")

    def check_terminal(self):
        terminal, client_side = os.openpty()
        fcntl.ioctl(client_side, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        try:
            with Command(self.shell_args(self.name), stdin=client_side, stdout=client_side,
                         stderr=client_side, env={**os.environ, "TERM": "xterm-256color"}) as client:
                os.close(client_side)
                expect_on_terminal(terminal, f"@{re.escape(self.name)}:", 30)
                # A line of its own: the terminal also shows the typed `sudo id -un`.
                os.write(terminal, b"sudo id -un\r")
                expect_on_terminal(terminal, "^root$", 15)
                os.write(terminal, b"exit 9\r")

                def ended():
                    read_terminal(terminal)
                    return client.process.poll() is not None

                require(wait_until(ended, 15), "SH8", "the shell did not end after `exit 9`")
                code = client.process.returncode
                require(code == 9, "SH8", f"the shell exited with {code}, expected 9")
        finally:
            os.close(terminal)
        passed(f"SH8 terminal: prompt with @{self.name}, `sudo id -un` is root, `exit 9` gives 9")

    def check_outdated(self):
        boot_id = ("cat", "/proc/sys/kernel/random/boot_id")
        before = self.sandbox(*boot_id).expect().stdout
        self.sandbox("sudo", "rm", GUEST_FILES).expect()
        refused = self.shell(self.name, "--", "printf", "x").expect(code=125, stdout="")
        require("was started by an older Firecrab" in refused.stderr, "SH8",
                f"the refusal does not say why: {refused.stderr[-2000:]}")
        done = self.shell(self.name, "--yes", "--", "printf", "x", limit=120).expect(stdout="x")
        require(self.sandbox(*boot_id).expect().stdout != before, "SH8",
                "the sandbox was not restarted")
        passed(f"SH8 older Firecrab: 125 without --yes, restarted with --yes in {done.seconds:.1f} s; "
               f"{self.memory()}")

    def check_two_new_terminals(self):
        # The host name of a VM is not the sandbox name; the same one in both
        # answers shows that both reached one VM.
        args = self.shell_args(self.second, "--distro", "ubuntu", "--yes", "--ram", "1024", "--", "sh", "-c",
                               'echo "$FIRECRAB_SANDBOX"; cat /proc/sys/kernel/hostname')
        with Command(args) as first, Command(args) as second:
            answers = [client.finish(180).expect() for client in (first, second)]
        outputs = [done.stdout for done in answers]
        require(outputs[0] == outputs[1], "SH8", f"the two terminals differ: {outputs}")
        require(outputs[0].splitlines()[0] == self.second, "SH8", f"not in {self.second}: {outputs[0]!r}")
        self.only_vm(self.second)
        passed(f"SH8 two terminals, one new name: one VM, both open "
               f"({answers[0].seconds:.1f} s, {answers[1].seconds:.1f} s); {self.memory()}")

    def manager_boots(self):
        """The boot IDs in the journal of the management VM, which outlives a restart."""
        return set(re.findall(r"\b[0-9a-f]{32}\b", self.manager("journalctl --list-boots --no-pager")))

    def check_two_terminals_service_off(self):
        boots = self.manager_boots()
        self.service_stopped = True
        run([self.cli, "service", "stop"], limit=120).expect()
        require(wait_until(lambda: not api_answers(), 15), "SH8", "the API still answers after `service stop`")
        args = self.shell_args(self.name, "--", "printf", "x")
        with Command(args) as first, Command(args) as second:
            answers = [client.finish(180).expect(stdout="x") for client in (first, second)]
        said = "".join(done.stderr for done in answers)
        # Two signs: the line catches a second start that ends the first VM
        # before its journal exists; the journal shows what really booted.
        # A controller (`runtime/controlled`) starts the VM in another process.
        if not (self.home / "runtime/controlled").is_file():
            require(said.count(START_LINE) == 1, "SH8",
                    f"the management VM was started {said.count(START_LINE)} times: {said}")
        new = self.manager_boots() - boots
        require(len(new) == 1, "SH8", f"the management VM booted {len(new)} times, expected once")
        self.service_stopped = False
        passed(f"SH8 two terminals, service off: one start of the management VM, both gave x "
               f"({answers[0].seconds:.1f} s, {answers[1].seconds:.1f} s); {self.memory()}")

    def block_dns(self):
        """Drops the DNS of the sandboxes, to the management VM and beyond."""
        route = self.manager(f"ip -o route get {self.only_vm(self.name)['ipv4']}")
        bridge = re.search(r" dev (\S+)", route)[1]
        rules = "".join(f'iifname "{bridge}" {protocol} dport 53 drop; ' for protocol in ("udp", "tcp"))
        chains = "".join(f"chain {hook} {{ type filter hook {hook} priority -10; {rules}}}\n"
                         for hook in ("input", "forward"))
        self.dns_table = f"qa_shell_{os.getpid()}"
        self.manager("nft -f -", stdin=f"table inet {self.dns_table} {{\n{chains}}}\n")

    def unblock_dns(self):
        if self.dns_table:
            table = f"table inet {self.dns_table}"
            self.manager(f"! nft list {table} >/dev/null 2>&1 || nft delete {table}")
            self.dns_table = None

    def check_no_internet(self):
        # Only a run that starts the sandbox looks at its DNS.
        self.stop_vm(self.only_vm(self.name)["id"])
        self.block_dns()
        done = self.shell(self.name, "--", "printf", "x").expect(stdout="x")
        require("no internet" in done.stderr, "SH8", f"no warning about the internet: {done.stderr[-2000:]}")
        memory = self.within(done.seconds, 10, "a shell without DNS")
        self.unblock_dns()
        require(wait_until(lambda: self.sandbox("getent", "hosts", "example.com").code == 0, 15),
                "SH8", "names do not resolve after the block is gone")
        passed(f"SH8 no DNS: shell after {done.seconds:.1f} s with a `no internet` warning, "
               f"DNS works again; {memory}")

    def stop_service(self):
        if self.service_stopped:
            # Without a look at the API: just after an interrupted `service stop`
            # it still answers. `service stop` returns when the service is down.
            run([self.cli, "service", "stop"], limit=120).expect()

    def start_service(self):
        # Also after a stop that failed: the service can be down all the same.
        if self.service_stopped:
            run([self.cli, "service", "start"], limit=300).expect()
            self.service_stopped = False

    def delete_sandbox(self, name, attempt):
        # The management VM goes on with a creation after its terminal ended.
        def prepared():
            return not any(setup["name"] == name and setup["state"] in ("queued", "running")
                           for setup in get("/api/workspace-setups"))

        def created():
            require(wait_until(prepared, 300), "SH8", f"{name} is still being created")

        def stop(vm_id):
            def state():
                return get(f"/api/vms/{vm_id}")["state"]

            require(wait_until(lambda: state() not in ("starting", "stopping", "pausing", "resuming"), 90),
                    "SH8", f"{name} stays {state()}")
            if state() in ("running", "paused"):
                self.stop_vm(vm_id)

        def delete():
            for vm in self.vms_named(name):
                attempt(lambda: stop(vm["id"]))
                attempt(lambda: self.vm("delete", vm["id"]))

        def gone():
            require(not self.vms_named(name), "SH8", f"{name} is still there")

        for step in (created, delete, gone):
            attempt(step)

    def cleanup(self):
        """Takes back what the run made or changed. Returns what did not work."""
        problems = []

        def attempt(step):
            """Runs `step`, whatever became of the steps before it."""
            try:
                step()
            except (Exception, SystemExit) as error:
                problems.append(str(error))

        for step in (self.stop_service, self.start_service, self.unblock_dns):
            attempt(step)
        for name in (self.second, self.name):
            self.delete_sandbox(name, attempt)
        return problems


def unique_seconds():
    """A `sleep` time that no other program in the sandbox uses."""
    return str(100_000 + uuid.uuid4().int % 800_000)


def own_home():
    """The home whose service this script may stop: never that of a person."""
    home = os.environ.get("FIRECRAB_MICROMANAGER_HOME")
    require(home, "SH8", "set FIRECRAB_MICROMANAGER_HOME to a home of its own; this test stops its service")
    installed = Path.home() / "Library/Application Support/Firecrab/micromanager"
    # `samefile` also sees another spelling on a file system that ignores case.
    same = os.path.realpath(home) == os.path.realpath(installed) or (
        os.path.exists(home) and installed.exists() and os.path.samefile(home, installed))
    require(not same, "SH8", f"{home} is the installed home; this test would stop its service")
    return Path(home).resolve()


def check_api(cli, home):
    """The API must be that of `home`, whose service this script stops. Another
    one lists, and would delete, the VMs of another installation.
    """
    try:
        answered = (get("/api/host").get("platform") or {}).get("controllerId")
    except (OSError, ValueError, http.client.HTTPException) as error:
        fail("SH8", f"the service of {home} does not run: no answer from {API} ({error}). "
                    f"Start it with `{cli} service start`.")
    identity = home / "runtime/resource-controller-id.json"
    try:
        own = json.loads(identity.read_text())
    except (OSError, ValueError) as error:
        fail("SH8", f"cannot read the identity of {home} ({error}). Start its service with `{cli} service start`.")
    require(answered == own, "SH8",
            f"the API at {API} does not belong to {home}: it names another controller than {identity}. "
            "Set FIRECRAB_API to the API of that home.")


def quiet(*_):
    pass


def calm():
    """From here on no signal interrupts. Children still get the default action."""
    for number in SIGNALS:
        signal.signal(number, quiet)


def interrupted(*_):
    calm()
    raise KeyboardInterrupt


def main():
    home = own_home()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cli", type=Path, required=True, help="the firecrab to test")
    cli = parser.parse_args().cli.resolve()
    require(API, "SH8", "set FIRECRAB_API to the API of FIRECRAB_MICROMANAGER_HOME")
    check_api(cli, home)
    qa = QA(cli, home)
    for name in (qa.name, qa.second):
        require(not qa.vms_named(name), "SH8", f"a VM named {name} already exists")
    # Also when INT was ignored at the start, as in a background job: the cleanup
    # must run, and the children must not inherit "ignored".
    for number in SIGNALS:
        if number != signal.SIGHUP or signal.getsignal(number) != signal.SIG_IGN:
            signal.signal(number, interrupted)

    failure = None
    try:
        for check in (
            qa.check_new_sandbox,
            qa.check_exit_code,
            qa.check_guest,
            qa.check_time_running,
            qa.check_time_stopped,
            qa.check_one_interrupt,
            qa.check_two_interrupts,
            qa.check_three_interrupts,
            qa.check_terminal,
            qa.check_outdated,
            qa.check_two_new_terminals,
            qa.check_two_terminals_service_off,
            qa.check_no_internet,
        ):
            check()
    except KeyboardInterrupt:
        failure = "FAILED SH8: interrupted"
    except SystemExit as error:
        failure = error.code
    except Exception:
        failure = f"FAILED SH8: {traceback.format_exc()}"
    calm()
    # From here on, output that nobody reads changes neither the cleanup nor the exit code.
    if failure:
        tell(failure, sys.stderr)
    tell(f"Cleaning up {qa.name} and {qa.second}")
    problems = qa.cleanup()
    for problem in problems:
        tell(f"FAILED SH8 cleanup: {problem}", sys.stderr)
    if failure or problems:
        sys.exit(1)
    tell("PASS SH8 firecrab shell from end to end")


if __name__ == "__main__":
    main()
