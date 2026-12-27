#!/usr/bin/env python3
"""QA SH1-SH7: run the guest scripts of `firecrab shell` on a real guest.

Use a disposable VM: SH2 and SH3 create accounts and leave them there.
With --account, `firecrab shell` has already prepared the sandbox. Only SH4-SH7
run then, as that account.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import contextlib
import json
import os
from pathlib import Path
import platform
import shlex
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid

API = os.environ.get("FIRECRAB_API", "http://127.0.0.1:5523").rstrip("/")
# Hosts with slow guests (a nested lab) scale every wait.
WAIT_FACTOR = int(os.environ.get("FIRECRAB_QA_WAIT_FACTOR", "1"))
SCRIPTS = Path(__file__).resolve().parents[1] / "firecrab-cli/src/sandbox_shell/guest"
ACCOUNT, SESSION, SIGNAL = (
    (SCRIPTS / f"{name}.sh").read_text() for name in ("account", "session", "signal")
)
STATE = "/var/lib/firecrab/shell-account"
SUDOERS = "/etc/sudoers.d/firecrab-shell"
HOSTNAME = '"$(cat /proc/sys/kernel/hostname)"'


def fail(case, detail):
    sys.exit(f"FAILED {case}: {detail}")


def require(condition, case, detail):
    if not condition:
        fail(case, detail)


def passed(line):
    print(f"PASS {line}", flush=True)


def wait_until(condition, seconds):
    deadline = time.monotonic() + seconds * WAIT_FACTOR
    while not condition():
        if time.monotonic() > deadline:
            return False
        time.sleep(0.2)
    return True


def get(path):
    # Never through a proxy: this is the API of this host.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(f"{API}{path}", timeout=30) as response:
        return response.read().decode()


def manager_proxy():
    """The way through the management VM, as in ci-qa-ssh.sh. Linux needs none."""
    if platform.system() == "Linux":
        return []
    host = os.environ.get("FIRECRAB_QA_MANAGER_HOST")
    key = os.environ.get("FIRECRAB_QA_MANAGER_KEY")
    if not host or not key:
        if os.environ.get("FIRECRAB_QA_REQUIRE_LIVE_GUEST") == "1":
            fail("SH1", "management VM SSH proxy is required for live guest login")
        print(f"WARNING SH1-SH7 skip live ssh on {platform.system()}")
        sys.exit(0)
    proxy = shlex.join([
        "/usr/bin/ssh", "-i", key,
        "-o", "BatchMode=yes",
        "-o", "ConnectTimeout=5",
        "-o", "StrictHostKeyChecking=accept-new",
        # Quoted: ssh splits the value at the spaces of "Application Support".
        "-o", f'UserKnownHostsFile="{Path(key).parent / "known_hosts"}"',
        f"root@{host}",
    ])
    return ["-o", f"ProxyCommand={proxy} -W %h:%p"]


class Guest:
    def __init__(self, vm, ipv4, folder):
        self.ipv4 = ipv4 or json.loads(get(f"/api/vms/{vm}"))["ipv4"]
        proxy = manager_proxy()
        key, known_hosts = folder / "key", folder / "known_hosts"
        key.touch(mode=0o600)
        key.write_text(get(f"/api/vms/{vm}/ssh-key"))
        host_key = json.loads(get(f"/api/vms/{vm}/ssh-host-key"))["publicKey"]
        known_hosts.write_text(f"{self.ipv4} {host_key}\n")
        self.options = [
            *proxy, "-i", str(key),
            "-o", "StrictHostKeyChecking=yes",
            "-o", f"UserKnownHostsFile={known_hosts}",
            "-o", "IdentitiesOnly=yes",
            "-o", "ConnectTimeout=5",
            "-o", "BatchMode=yes",
        ]

    def ssh(self, user, command, terminal="-T"):
        return ["ssh", *self.options, terminal, f"{user}@{self.ipv4}", command]

    def run(self, user, command, stdin="", timeout=60):
        return subprocess.run(
            self.ssh(user, command), input=stdin.encode(), capture_output=True,
            timeout=timeout * WAIT_FACTOR,
        )

    def output(self, case, user, command, **options):
        done = self.run(user, command, **options)
        require(done.returncode == 0, case,
                f"`{command}` exited with {done.returncode}: {done.stderr.decode()[-2000:]}")
        return done.stdout.decode().strip()

    def account(self, case, action, wanted):
        """What `firecrab shell` runs before it logs in."""
        return self.output(case, "root", f"sh -s -- {action} {wanted}", stdin=ACCOUNT, timeout=900)

    def running(self, seconds):
        """Whether `sleep <seconds>` runs. The brackets keep grep from finding itself."""
        pattern = f"[{seconds[0]}]{seconds[1:]}"
        return self.run("root", f"grep -qzx '{pattern}' /proc/[0-9]*/cmdline 2>/dev/null").returncode == 0


def session(args, job=None):
    """The command line that `firecrab shell` sends."""
    variables = "FIRECRAB_SANDBOX=qa" + (f" FIRECRAB_JOB={job}" if job else "")
    shell = "/bin/bash -lc" if args else "/bin/sh -c"
    return f"exec env {variables} {shell} {shlex.join([SESSION, 'firecrab-shell', *args])}"


def unique_seconds():
    """A `sleep` time that no other program on the guest uses."""
    return str(100_000 + uuid.uuid4().int % 800_000)


def check_guest(guest):
    """SH1: `check` changes nothing. Returns whether this guest can have an account."""
    files = f"cksum /etc/passwd /etc/group /etc/shadow /etc/hosts; ls -d {STATE} {SUDOERS} 2>/dev/null || :"
    before = guest.output("SH1", "root", files)
    has_apt = guest.run("root", "command -v apt-get").returncode == 0
    answer = guest.account("SH1", "check", "root")
    expected = "missing" if has_apt else "unsupported"
    require(answer == expected, "SH1", f"check answered '{answer}', expected {expected}")
    require(guest.output("SH1", "root", files) == before, "SH1", "check changed the guest")
    # Disks from the image catalog have no Firecrab boot script.
    named = f"[ ! -e /etc/firecrab/rc.boot ] || grep -qwF -- {HOSTNAME} /etc/hosts"
    require(guest.run("root", named).returncode == 0,
            "SH1", "the boot script did not name the VM in /etc/hosts")
    passed(f"SH1 check={answer}")
    return has_apt


def check_two_creates(guest):
    """SH2: two terminals that open a new sandbox at the same time share one account."""
    name = f"fcsh{os.getpid()}"
    with ThreadPoolExecutor(2) as pool:
        answers = list(pool.map(lambda _: guest.account("SH2", "create", name), range(2)))
    require(answers == [f"ready {name}"] * 2, "SH2", f"create answered {answers}")
    require(guest.output("SH2", "root", f"grep -c '^{name}:' /etc/passwd") == "1",
            "SH2", f"{name} is not in /etc/passwd exactly once")
    require(guest.output("SH2", "root", f"cat {SUDOERS}") == f"{name} ALL=(ALL:ALL) NOPASSWD:ALL",
            "SH2", "the sudoers file does not hold exactly one rule")
    answer = guest.account("SH2", "check", "other")
    require(answer == f"ready {name}", "SH2", f"a later check answered '{answer}'")
    passed(f"SH2 two creates share {name}")


def check_other_accounts(guest):
    """SH3: a name in use gives `dev`, and an account that was cut short is made again.

    Returns the account that the next checks use. Its /etc/hosts line comes from `create`.
    """
    guest.output("SH3", "root", f"""set -e
        if grep '^dev:' /etc/passwd >&2; then exit 1; fi
        rm {STATE}
        hosts=$(grep -vwF -- {HOSTNAME} /etc/hosts || :)
        echo "$hosts" > /etc/hosts""")
    answer = guest.account("SH3", "create", "root")
    require(answer == "ready dev", "SH3", f"a name in use answered '{answer}', expected ready dev")
    guest.output("SH3", "root", f"rm -r /home/dev && echo user=dev > {STATE}")
    answer = guest.account("SH3", "create", "other")
    require(answer == "ready dev", "SH3", f"an unfinished account answered '{answer}'")
    require(guest.output("SH3", "dev", "ls -d ~/.bashrc") == "/home/dev/.bashrc",
            "SH3", "the unfinished account has no home")
    passed("SH3 a name in use and an unfinished account")
    return "dev"


def check_sudo(guest, user):
    """SH4: sudo works, and does not wait for DNS to look up the VM's own name."""
    uid, seconds = guest.output(
        "SH4", user, "start=$(date +%s); sudo -n id -u && echo $(($(date +%s) - start))",
    ).split()
    require(uid == "0", "SH4", f"sudo runs as user ID {uid}")
    require(int(seconds) <= 3 * WAIT_FACTOR, "SH4", f"sudo took {seconds} s")
    address = guest.output("SH4", user, 'getent hosts "$(hostname)"')
    passed(f"SH4 {user} sudo {seconds} s, {address.split()[0]}")


def check_commands(guest, user):
    """SH5: arguments, output and exit codes pass through unchanged."""
    words = ["it's", "a  b", "$HOME", "*", "", "한글\n줄"]
    for args, code, output in [
        (["printf", "x"], 0, "x"),
        (["printf", "[%s]", *words], 0, "".join(f"[{word}]" for word in words)),
        (["sh", "-c", "exit 7"], 7, ""),
        (["no-such-command"], 127, ""),
        (["sh", "-c", "kill -SEGV $$"], 139, ""),
        (["sh", "-c", 'echo "$FIRECRAB_SANDBOX${FIRECRAB_JOB-}"'], 0, "qa\n"),
    ]:
        done = guest.run(user, session(args, uuid.uuid4().hex))
        got = (done.returncode, done.stdout.decode())
        require(got == (code, output), "SH5",
                f"{args} gave {got}, expected {(code, output)}: {done.stderr.decode()[-2000:]}")
    done = guest.run(user, session([], uuid.uuid4().hex), stdin="echo from stdin\nexit 3\n")
    require((done.returncode, done.stdout) == (3, b"from stdin\n"), "SH5",
            f"a login shell without a terminal gave {done.returncode}, {done.stdout}")
    passed("SH5 arguments, output and exit codes")


def check_signal(guest, user):
    """SH6: Ctrl-C without a terminal ends the program in the sandbox."""
    job, seconds = uuid.uuid4().hex, unique_seconds()
    client = subprocess.Popen(
        guest.ssh(user, session(["sleep", seconds], job)),
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    try:
        require(wait_until(lambda: guest.running(seconds), 15), "SH6", "the command did not start")
        sent = time.monotonic()
        guest.output("SH6", user, f"sh -c {shlex.join([SIGNAL, 'signal.sh', job, 'INT'])}")
        code = client.wait(5 * WAIT_FACTOR)
    except subprocess.TimeoutExpired:
        fail("SH6", "the command still runs after INT")
    finally:
        client.kill()
        client.communicate()
    require(code == 130, "SH6", f"exit code {code}, expected 130")
    require(not guest.running(seconds), "SH6", "the program still runs in the sandbox")
    left = guest.output("SH6", user, "ls -A ~ | grep firecrab-job || :")
    require(left == "", "SH6", f"left behind: {left}")
    passed(f"SH6 INT ends the command with 130 in {time.monotonic() - sent:.1f} s")


def check_closed_terminal(guest, user):
    """SH7: closing the terminal ends what ran in it."""
    seconds = unique_seconds()
    terminal, client_side = os.openpty()
    os.set_blocking(terminal, False)

    def started():
        # ssh does not go on while nobody reads what the terminal shows.
        with contextlib.suppress(OSError):
            while os.read(terminal, 65536):
                pass
        return guest.running(seconds)

    client = subprocess.Popen(
        guest.ssh(user, session([]), terminal="-t"),
        stdin=client_side, stdout=client_side, stderr=client_side, start_new_session=True,
    )
    os.close(client_side)
    try:
        os.write(terminal, f"sleep {seconds}\n".encode())
        require(wait_until(started, 15), "SH7", "the login shell did not start the program")
    finally:
        client.kill()
        client.wait()
        os.close(terminal)
    require(wait_until(lambda: not guest.running(seconds), 5), "SH7", "the program outlives its terminal")
    passed("SH7 a closed terminal leaves no program behind")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("vm", help="VM ID")
    parser.add_argument("ipv4", nargs="?")
    parser.add_argument("--account", help="the account that `firecrab shell` prepared")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        guest = Guest(options.vm, options.ipv4, Path(folder))
        user = options.account
        if not user:
            if not check_guest(guest):
                return
            check_two_creates(guest)
            user = check_other_accounts(guest)
        check_sudo(guest, user)
        check_commands(guest, user)
        check_signal(guest, user)
        check_closed_terminal(guest, user)


if __name__ == "__main__":
    main()
