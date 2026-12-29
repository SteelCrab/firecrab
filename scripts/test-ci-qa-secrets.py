#!/usr/bin/env python3
"""Check Secrets QA reporting and build gates without launching services."""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("qa_secrets", Path(__file__).with_name("ci-qa-secrets.py"))
qa = importlib.util.module_from_spec(spec)
spec.loader.exec_module(qa)


class SecretsQaTests(unittest.TestCase):
    def run_qa(self, failed_stage=None):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            results = root / "report"
            calls = []

            def run(name, command, output, env):
                calls.append(name)
                return {"name": name, "status": "FAILED" if name == failed_stage else "PASS", "exitCode": int(name == failed_stage)}

            with patch.object(qa, "ROOT", root), patch.object(qa, "git", return_value="fixture-revision"), patch.object(qa, "run_stage", side_effect=run), patch.object(qa.sys, "platform", "linux"), patch.object(qa.sys, "argv", ["ci-qa-secrets.py", "--results-dir", str(results)]):
                code = qa.main()
            return code, json.loads((results / "summary.json").read_text()), calls

    def test_report_covers_build_and_isolated_api_tests(self):
        code, report, calls = self.run_qa()
        self.assertEqual(code, 0)
        self.assertEqual(calls, ["api-build", "api-tests"])
        self.assertEqual([stage["status"] for stage in report["stages"]], ["PASS", "PASS"])

    def test_failure_still_runs_later_checks_and_returns_nonzero(self):
        code, report, calls = self.run_qa(failed_stage="api-build")
        self.assertEqual(code, 1)
        self.assertIn("api-tests", calls)
        self.assertEqual(report["exitCode"], 1)


if __name__ == "__main__":
    unittest.main()
