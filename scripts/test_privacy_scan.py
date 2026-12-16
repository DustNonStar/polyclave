"""Run with python3 scripts/test_privacy_scan.py. Never use the real checkout as a fixture."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SCAN = Path(__file__).resolve().with_name("privacy-scan.sh")
CONTACT = "synthetic" + "@" + "private.invalid"


class PrivacyScan(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)
        self.env = {
            "HOME": tmp.name,
            "PATH": os.environ["PATH"],
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "Test",
            "GIT_COMMITTER_NAME": "Test",
            "GIT_AUTHOR_EMAIL": "test@users.noreply.github.com",
            "GIT_COMMITTER_EMAIL": "test@users.noreply.github.com",
        }
        self.git("init", "-q")
        self.commit("base")
        self.base = self.git("rev-parse", "HEAD")

    def git(self, *args):
        return subprocess.check_output(
            ["git", *args], cwd=self.repo, env=self.env, text=True
        ).strip()

    def add(self, name, body=b"sample\n"):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body)
        self.git("add", "--", name)

    def commit(self, message="sample"):
        self.git("commit", "-q", "--allow-empty", "-m", message)

    def scan(self, expected, *args):
        result = subprocess.run(
            [str(SCAN), *args], cwd=self.repo, env=self.env,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        self.assertEqual(result.returncode, expected, result.stdout)
        self.assertEqual("privacy-scan: clean" in result.stdout, expected == 0)
        if expected == 2:
            self.assertIn("incomplete", result.stdout)
        self.assertNotIn(CONTACT, result.stdout)
        return result.stdout

    def test_resolve_commits_before_reporting_clean(self):
        self.scan(2)  # No origin/main in this fixture.
        self.scan(2, "refs/heads/missing")
        self.scan(2, "HEAD^{tree}")
        self.scan(2, "--help")
        self.git("update-ref", "refs/remotes/origin/main", self.base)
        self.scan(0)
        self.git("symbolic-ref", "HEAD", "refs/heads/unborn")
        self.scan(2, self.base)

    def test_clean_and_finding_are_distinct(self):
        self.add("file", b"ok@example.org\n")
        self.commit()
        self.scan(0, self.base)
        self.add("file", CONTACT.encode())
        self.commit()
        self.scan(1, self.base)

    def test_git_failure_does_not_become_a_no_match(self):
        self.add("file")
        self.commit()
        self.add("file", b"changed\n")
        self.commit()
        shim = self.repo / "git"
        shim.write_text(
            '#!/bin/sh\n'
            'if [ "$1" = "$FAIL_AT" ]; then exit 19; fi\n'
            'exec "$REAL_GIT" "$@"\n'
        )
        shim.chmod(0o700)
        self.env["REAL_GIT"] = shutil.which("git")
        self.env["PATH"] = str(self.repo) + os.pathsep + self.env["PATH"]
        for command in ("rev-parse", "rev-list", "diff-tree", "cat-file", "diff"):
            with self.subTest(command=command):
                self.env["FAIL_AT"] = command
                self.scan(2, self.base)

    def test_missing_runtime_and_partial_file_listing_are_incomplete(self):
        self.add("file")
        self.commit()
        path = self.env["PATH"]
        self.env["PATH"] = str(self.repo)
        self.assertIn("python3", self.scan(2, self.base))
        self.env["REAL_GIT"] = shutil.which("git")
        shim = self.repo / "git"
        shim.write_text(
            '#!/bin/sh\n'
            'if [ "$1" = diff-tree ]; then printf partial; exit 0; fi\n'
            'exec "$REAL_GIT" "$@"\n'
        )
        shim.chmod(0o700)
        self.env["PATH"] += os.pathsep + path
        self.scan(2, self.base)

    def test_author_and_committer_must_both_be_noreply(self):
        for field in ("GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"):
            with self.subTest(field=field):
                old = self.env[field]
                self.env[field] = CONTACT
                self.commit()
                self.env[field] = old
                self.scan(1, "HEAD^")


if __name__ == "__main__":
    unittest.main()
