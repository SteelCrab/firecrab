#!/usr/bin/env python3
"""Check the SSH QA script with a fake API and guest, and no network."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent
TRANSPORT = r'''#!/usr/bin/env python3
import json, os, pathlib, sys
args = sys.argv[1:]
url = next(arg for arg in args if arg.startswith('http://'))
route = url.split('/api/', 1)[1]
root = pathlib.Path(os.environ['SSH_QA_TEST_ROOT'])
if route.endswith('/ssh-key'):
    body = '-----BEGIN OPENSSH PRIVATE KEY-----\nprivate-key-must-not-be-logged\n'
elif route.endswith('/ssh-host-key/check'):
    count_file = root / 'checks'
    count = int(count_file.read_text()) + 1 if count_file.exists() else 1
    count_file.write_text(str(count))
    ready = os.environ['SSH_QA_TEST_READY'] == '1' or count > 1
    body = json.dumps({'status': 'match' if ready else 'unreachable'})
elif route.endswith('/ssh-host-key'):
    body = json.dumps({'fingerprint': 'SHA256:fixture', 'publicKey': 'ssh-ed25519 fixture'})
elif route.endswith('/log'):
    body = json.dumps({'consoleLog': (root / 'console').read_text()})
else:
    raise SystemExit('unexpected API route ' + route)
if '-o' in args:
    pathlib.Path(args[args.index('-o') + 1]).write_text(body)
else:
    print(body)
if '-w' in args:
    print(200, end='')
'''

# Stands in for ssh, scp and sftp. It only recognizes the script's commands and
# never runs one: they create and remove users.
GUEST = r'''#!/usr/bin/env python3
import os, pathlib, re, sys
root = pathlib.Path(os.environ['SSH_QA_TEST_ROOT'])
tool, args = pathlib.Path(sys.argv[0]).name, sys.argv[1:]
fault = os.environ['SSH_QA_TEST_FAULT']
def store(local, remote):
    data = pathlib.Path(local).read_bytes()
    (root / pathlib.Path(remote).name).write_bytes(data[1:] if fault == tool else data)
if tool == 'sftp':
    assert args[args.index('-b') + 1] == '-'
    store(*re.fullmatch('put (\\S+) (\\S+)\n', sys.stdin.read()).groups())
    sys.exit()
if tool == 'scp':
    assert '-O' not in args
    store(args[-2], args[-1].split(':', 1)[1])
    sys.exit()
target = next(arg for arg in args if arg.endswith('@192.0.2.1'))
user, command = target.split('@')[0], ' '.join(args[args.index(target) + 1:])
with (root / 'commands').open('a') as log:
    log.write(user + ': ' + command + '\n')
if user != 'root':
    if fault == 'login':
        sys.exit(255)
    print(0 if fault == 'root-login' else 1000)
elif command == 'uname -s':
    print('Linux')
elif command.startswith('cat /tmp/'):
    sys.stdout.buffer.write((root / re.match('cat /tmp/(\\S+);', command)[1]).read_bytes())
'''


class SshQaTests(unittest.TestCase):
    def run_qa(self, console, ready=False, live=False, fault=""):
        with tempfile.TemporaryDirectory(prefix="firecrab-ssh-qa-") as temporary:
            root = Path(temporary)
            (root / "console").write_text(console)
            for name, content in {
                "curl": TRANSPORT,
                "uname": f"#!/bin/sh\necho {'Linux' if live else 'Darwin'}\n",
                "sleep": "#!/bin/sh\nexit 0\n",
                "ssh": GUEST,
                "scp": GUEST,
                "sftp": GUEST,
            }.items():
                tool = root / name
                tool.write_text(content)
                tool.chmod(0o755)
            env = {
                key: value for key, value in os.environ.items()
                if not key.startswith("FIRECRAB_QA_")
            }
            env.update({
                "PATH": str(root) + os.pathsep + os.environ["PATH"],
                "FIRECRAB_API": "http://qa.invalid:5523",
                "SSH_QA_TEST_ROOT": str(root),
                "SSH_QA_TEST_READY": "1" if ready else "0",
                "SSH_QA_TEST_FAULT": fault,
            })
            result = subprocess.run(
                ["bash", str(ROOT / "ci-qa-ssh.sh"), "fixture", "192.0.2.1"],
                env=env, text=True, capture_output=True, timeout=15,
            )
            commands = root / "commands"
            self.guest_commands = commands.read_text() if commands.exists() else ""
            return result, int((root / "checks").read_text())

    def test_package_failure_preserves_bounded_console_without_private_key(self):
        console = "discarded-old-line\n"
        console += "\n".join(f"old log {number}" for number in range(100))
        console += "\n" + "x" * 20000 + "\n"
        console += "\nWARNING: fetching APKINDEX: temporary error\n"
        console += "FIRECRAB_PACKAGES_FAILED base-packages\n"
        console += "FIRECRAB_SSHD skipped: no /usr/sbin/sshd\n"
        result, checks = self.run_qa(console)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(checks, 1)
        self.assertIn("FAILED V8c", result.stderr)
        self.assertIn("fetching APKINDEX: temporary error", result.stderr)
        self.assertNotIn("discarded-old-line", result.stderr)
        self.assertLess(len(result.stderr), 17000)
        self.assertNotIn("private-key-must-not-be-logged", result.stdout + result.stderr)

    def test_incomplete_boot_can_recover_without_package_failure(self):
        result, checks = self.run_qa("FIRECRAB_NETWORK_READY 192.0.2.1\n")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(checks, 2)
        self.assertIn("PASS V8c", result.stdout)
        self.assertNotIn("Guest console", result.stderr)

    def test_ready_ssh_does_not_report_old_package_failure(self):
        result, checks = self.run_qa(
            "FIRECRAB_PACKAGES_FAILED\nFIRECRAB_SSHD skipped: no /usr/sbin/sshd\n",
            ready=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(checks, 1)
        self.assertNotIn("Guest console", result.stderr)

    def assert_user_removed(self):
        created = re.search(r"useradd -m (\w+)", self.guest_commands)
        self.assertIsNotNone(created, self.guest_commands)
        self.assertIn(f"userdel -r {created[1]}", self.guest_commands)

    def test_live_guest_gets_files_and_an_ordinary_login(self):
        result, _ = self.run_qa("", ready=True, live=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("PASS V8d ssh root@192.0.2.1 Linux", result.stdout)
        self.assertIn("PASS V8e", result.stdout)
        self.assertRegex(result.stdout, r"PASS V8f ssh fcqa\d+@192\.0\.2\.1 uid=1000")
        self.assertRegex(self.guest_commands, r"(?m)^fcqa\d+: grep -q '\^root:' /etc/passwd")
        self.assertIn("/dev/shm/", self.guest_commands)
        self.assert_user_removed()

    def test_a_file_that_arrives_changed_fails(self):
        for tool in ("scp", "sftp"):
            with self.subTest(tool=tool):
                result, _ = self.run_qa("", ready=True, live=True, fault=tool)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"FAILED V8e: the file that {tool} sent", result.stderr)

    def test_a_failed_ordinary_login_still_removes_the_user(self):
        for fault in ("login", "root-login"):
            with self.subTest(fault=fault):
                result, _ = self.run_qa("", ready=True, live=True, fault=fault)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("FAILED V8f", result.stderr)
                self.assert_user_removed()


if __name__ == "__main__":
    unittest.main()
