#!/usr/bin/env python3
"""Run isolated PipeSecrets QA on Linux; never connect to an installed API."""

import argparse
import datetime
import json
import os
from pathlib import Path
import platform
import shlex
import shutil
import signal
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def run_stage(name, command, results, env):
    log = results / f"{name}.log"
    print(f"RUN {name}: {shlex.join(command)}", flush=True)
    with log.open("w") as output:
        try:
            process = subprocess.Popen(
                command, cwd=ROOT, env=env, stdout=output,
                stderr=subprocess.STDOUT, start_new_session=True,
            )
        except OSError as error:
            output.write(str(error))
            code = 127
        else:
            try:
                code = process.wait(timeout=900)
            except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
                if isinstance(error, KeyboardInterrupt):
                    raise
                code = 124
    status = "PASS" if code == 0 else "FAILED"
    print(f"{status} {name} (exit {code}); {log}", flush=True)
    return {"name": name, "status": status, "command": command, "exitCode": code, "log": str(log)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results-dir", type=Path, help="New directory for this run's report and logs")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("Run in Linux or the managed Debian environment; a native macOS API build is not supported")
    for executable in ("git", "cargo"):
        if shutil.which(executable) is None:
            parser.error(f"Required executable is missing: {executable}")
    timestamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    results = (args.results_dir or ROOT / "target/qa/secrets" / timestamp).resolve()
    results.mkdir(parents=True, exist_ok=False)
    env = os.environ.copy()
    report = {
        "revision": git("rev-parse", "HEAD"),
        "dirty": bool(git("status", "--porcelain")),
        "os": platform.platform(), "architecture": platform.machine(),
        "virtualization": "Isolated API tests without guest boot",
        "startedAt": timestamp, "resultsDir": str(results), "stages": [],
    }
    stages = [
        ("api-build", ["cargo", "build", "-p", "firecrab-api", "--locked"]),
        ("api-tests", ["cargo", "test", "-p", "firecrab-api", "secrets::", "--locked"]),
    ]
    for name, command in stages:
        report["stages"].append(run_stage(name, command, results, env))
    failed = any(stage["status"] != "PASS" for stage in report["stages"])
    report["exitCode"] = int(failed)
    (results / "summary.json").write_text(json.dumps(report, indent=2) + "\n")
    lines = ["# PipeSecrets QA", "", f"Revision: `{report['revision']}`; dirty: `{report['dirty']}`.", "", "| Case | Result |", "| --- | --- |"]
    lines += [f"| {stage['name']} | {stage['status']} |" for stage in report["stages"]]
    lines += ["", "Live AWS account checks are separate.", ""]
    (results / "summary.md").write_text("\n".join(lines))
    print(f"Report: {results / 'summary.json'}", flush=True)
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
