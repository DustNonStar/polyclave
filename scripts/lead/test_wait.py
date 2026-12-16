"""Exercise wait.sh against an isolated fake CLI, not a live owner daemon."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


FAKE = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path

home = Path.home()
case = os.environ["CASE"]
secret = os.environ["POLYCLAVE_TOKEN"]
assert secret not in " ".join(sys.argv)
assert os.environ["POLYCLAVE_STATE_DIR"] == str(home / "test state")
if sys.argv[1:] == ["status", "--json"]:
    assert not os.environ.get("POLYCLAVE_DAEMON_URL")
    if case == "stopped":
        sys.exit(1)
    print(json.dumps({"status":"running", "pid":1, "port":48525,
                      "state_dir":os.environ["POLYCLAVE_STATE_DIR"]}))
    sys.exit(0)

assert sys.argv[1:] == ["mcp-lead", "--no-autostart"]
if case == "url":
    assert os.environ["POLYCLAVE_DAEMON_URL"] == "http://localhost:48991"
else:
    assert os.environ["POLYCLAVE_PORT"] == ("48875" if case == "port" else "48525")
print(secret, file=sys.stderr)  # A CLI diagnostic must not reach the host log.
initialized = False
for line in sys.stdin:
    req = json.loads(line)
    method = req["method"]
    if method == "initialize":
        result = {"protocolVersion":"2025-06-18", "capabilities":{"tools":{}}}
    elif method == "notifications/initialized":
        initialized = True
        continue
    else:
        assert initialized and method == "tools/call"
        assert req["params"]["name"] == "wait_runs"
        args = req["params"]["arguments"]
        ids = args["run_ids"]
        assert 0 < len(ids) <= 64
        assert 1 <= args["timeout_secs"] <= 3600
        assert not args.get("notify") and os.environ.get("POLYCLAVE_CLI_NOTIFY") != "1"
        with (home / "requests").open("a") as log:
            print(json.dumps(ids), file=log)
        seen = (home / "requests").read_text().splitlines()
        if case == "hang" or (case == "partial_timeout" and len(seen) > 1):
            sys.stdin.read()  # Wait for EOF, no sleep or real network.
            break
        if case in ("unavailable", "missing"):
            msg = ("Runs not found: " if case == "missing" else "HTTP 503: ") + secret
            result = {"isError":True, "content":[{"type":"text","text":msg}]}
        else:
            statuses = {"rfailed":"failed", "rreview":"needs_review", "rint":"interrupted",
                        "rstuck":"running", "runseen":"unknown", "rnew":"new_state"}
            runs = [{"id":i, "status":statuses.get(i, "done"), "detail":secret} for i in ids]
            if case in ("rotate", "partial_timeout") and len(seen) == 1:
                runs[0]["status"] = "pending"
            if case == "omitted":
                runs.pop()
            data = {"completed":not (case in ("rotate", "partial_timeout") and len(seen) == 1), "runs":runs}
            result = {"isError":False, "content":[{"type":"text","text":json.dumps(data)}]}
    print(json.dumps({"jsonrpc":"2.0", "id":req["id"], "result":result}), flush=True)
'''


class WaitRuns(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="wait fixture ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.secret = "nonsecret-fixture-marker"
        for tool, body in (("polyclaved", FAKE), ("curl", """#!/bin/sh
echo '{"run":{"status":"done"}}'
""")):
            path = self.root / tool
            path.write_text(body)
            path.chmod(0o755)

    def wait(self, *ids, case="normal", **settings):
        env = dict(HOME=str(self.root), PATH=str(self.root) + os.pathsep + os.environ["PATH"],
                   POLYCLAVE_STATE_DIR=str(self.root / "test state"), CASE=case,
                   POLYCLAVE_TOKEN=self.secret, POLYCLAVE_CLI_NOTIFY="1", **settings)
        proc = subprocess.run([Path(__file__).resolve().with_name("wait.sh"), *ids],
                              env=env, cwd=self.root, text=True, capture_output=True, timeout=6)
        self.assertNotIn(self.secret, proc.stdout + proc.stderr)
        return proc

    def test_discovery_and_explicit_endpoints(self):
        for case, settings in (("normal", {}), ("port", {"POLYCLAVE_PORT":"48875"}),
                               ("url", {"POLYCLAVE_DAEMON_URL":"http://localhost:48991"})):
            with self.subTest(case=case):
                proc = self.wait("r1", "r2", case=case, **settings)
                self.assertEqual(proc.returncode, 0, proc.stderr)
                self.assertEqual(proc.stdout.splitlines(), ["r1=done", "r2=done"])

    def test_batches_rotate_and_keep_partial_progress(self):
        ids = ["r%d" % n for n in range(65)]
        proc = self.wait(*ids, "r0", case="rotate")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertCountEqual(proc.stdout.splitlines(), [x + "=done" for x in ids])
        seen = (self.root / "requests").read_text().splitlines()
        self.assertEqual([json.loads(x) for x in seen], [ids[:64], ["r64"], ["r0"]])

    def test_timeout_keeps_latest_pending_and_terminal_results(self):
        proc = self.wait("r1", "r2", case="partial_timeout", POLYCLAVE_WAIT_TIMEOUT_SECS="2")
        self.assertEqual(proc.returncode, 124, proc.stderr)
        self.assertCountEqual(proc.stdout.splitlines(), ["r1=pending", "r2=done"])

    def test_non_success_terminal_states(self):
        proc = self.wait("rfailed", "rreview", "rint", "rok")
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(proc.stdout.splitlines(), ["rfailed=failed", "rreview=needs_review",
                                                    "rint=interrupted", "rok=done"])

    def test_no_false_success_or_diagnostic_leak(self):
        for case, run_id, code in (("stopped", "r1", 4), ("unavailable", "r1", 4),
                                   ("missing", "r1", 3), ("omitted", "r1", 3),
                                   ("normal", "runseen", 3), ("normal", "rnew", 3),
                                   ("normal", "rstuck", 3), ("hang", "r1", 124)):
            with self.subTest(case=case, run_id=run_id):
                proc = self.wait(run_id, case=case, POLYCLAVE_WAIT_TIMEOUT_SECS="2" if case == "hang" else "10")
                self.assertEqual(proc.returncode, code, proc.stderr)
                self.assertIn(run_id + "=", proc.stdout)
                self.assertTrue(proc.stderr)

    def test_invalid_inputs(self):
        self.assertEqual(self.wait().returncode, 2)
        self.assertEqual(self.wait("r a").returncode, 2)
        self.assertEqual(self.wait("r1", POLYCLAVE_WAIT_TIMEOUT_SECS="0").returncode, 2)


if __name__ == "__main__":
    unittest.main()
