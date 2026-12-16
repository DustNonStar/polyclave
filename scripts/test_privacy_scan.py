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

    def test_special_names_and_committed_size_not_checkout_size(self):
        filename = "nested/a b\t\n雪 [*]\"\\-.txt"
        self.add(filename, b"x" * 400000)
        self.commit()
        self.scan(0, self.base)
        self.add(filename, b"x" * 400001)
        self.commit()
        self.add(filename, b"small")
        self.assertIn("over 400 KB", self.scan(1, "HEAD^"))
        self.commit()
        self.scan(0, "HEAD^")
        self.scan(1, self.base)  # Transient oversized blob was still published.

    def test_lock_size_exception_still_inspects_contents(self):
        self.add("Cargo.lock", b"x" * 400001)
        self.commit()
        self.scan(0, self.base)
        self.add("Cargo.lock", b"x" * 400001 + b"\n" + CONTACT.encode())
        self.commit()
        self.scan(1, self.base)

    def test_nested_rename_and_filename_rules(self):
        self.add("nested/original")
        self.commit()
        self.git("mv", "--", "nested/original", "nested/.env with\nspace")
        self.commit()
        self.assertIn("prohibited path", self.scan(1, "HEAD^"))
        for name in ("dir/node_modules/file", "temp/.state-app/data",
                     "sub/local-auth.token", "nested/" + CONTACT):
            with self.subTest(name=name):
                self.add(name)
                self.commit()
                self.scan(1, "HEAD^")

    def test_commit_body_and_attribution(self):
        self.commit(
            "Allowed attribution\n\n"
            "Co-authored-by: Codex <noreply" + "@openai.com>\n"
            "Co-Authored-By: Claude Opus 5.5 <noreply" + "@anthropic.com>\n"
            "Co-authored-by: test[bot] <100+test[bot]@users.noreply.github.com>"
        )
        self.scan(0, self.base)
        for message in ("subject " + CONTACT, "subject\n\n" + CONTACT,
                        "subject\n\nCo-authored-by: Test <" + CONTACT + ">",
                        "subject\n\nordinary address: noreply" + "@openai.com"):
            with self.subTest(message=message):
                self.commit(message)
                self.scan(1, "HEAD^")
        self.env["GIT_AUTHOR_NAME"] = CONTACT
        self.commit()
        self.scan(1, "HEAD^")

    def test_private_paths_and_synthetic_markers(self):
        for body in (b"/" + b"home/Example", b"C:/" + b"Users/Example",
                     b"sk-" + b"a" * 24, b"gh" + b"o_" + b"b" * 24):
            with self.subTest(body=body):
                self.add("sample", body)
                self.commit()
                output = self.scan(1, "HEAD^")
                self.assertIn("private path or secret", output)
                self.assertNotIn(body.decode(), output)

    def test_binary_is_checked_in_full_and_not_echoed(self):
        self.add("image.bin", b"\x00\xff\xfecommon metadata\n")
        self.commit()
        self.scan(0, self.base)
        payload = b"\x00\xff" + CONTACT.encode() + b"\0\n"
        self.add("image.bin", payload)
        self.commit()
        self.scan(1, "HEAD^")
        self.add("image.bin", payload + b"extra bytes")
        self.commit()
        self.scan(1, "HEAD^")

    def test_only_new_text_and_no_blanket_scanner_exemption(self):
        self.add("old", CONTACT.encode() + b"\n")
        self.commit()
        self.add("old", CONTACT.encode() + b"\nextra line\n")
        self.commit()
        self.scan(0, "HEAD^")
        self.add("scripts/privacy-scan.sh", b"++ " + CONTACT.encode())
        self.commit()
        self.scan(1, "HEAD^")

    def test_merge_resolution_and_transient_added_lines(self):
        # Construct a two-parent object in the isolated fixture. Neither parent
        # contains the resolution text. Do not involve a real branch or checkout.
        other = self.git("commit-tree", "HEAD^{tree}", "-p", self.base, "-m", "side")
        self.commit("first")
        self.add("resolution", CONTACT.encode())
        merge = self.git("commit-tree", self.git("write-tree"), "-p", "HEAD",
                         "-p", other, "-m", "resolution")
        self.git("update-ref", "HEAD", merge)
        self.add("resolution", b"fixed")
        self.commit()
        self.scan(0, "HEAD^")
        self.scan(1, self.base)


if __name__ == "__main__":
    unittest.main()
