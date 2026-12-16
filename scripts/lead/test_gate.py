"""Real gate entry point, detached Git worktrees and offline check doubles."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class HostGate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="host gate ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.repo = self.root / "repo"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.repo.mkdir()
        self.env = dict(
            HOME=str(self.root), POLYCLAVE_HC=str(self.root / "checks"),
            PATH=str(self.bin) + os.pathsep + os.environ["PATH"], GIT_CONFIG_NOSYSTEM="1",
        )
        self.script = self.repo / "scripts/lead/gate.sh"
        self.script.parent.mkdir(parents=True)
        shutil.copy2(Path(__file__).with_name("gate.sh"), self.script)
        ui = self.repo / "apps/polyclave-app/ui"
        (ui / "node_modules").mkdir(parents=True)
        (ui / "src/generated").mkdir(parents=True)
        (ui / "src/generated/proto.ts").touch()

        def git(*args):
            subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True,
                           capture_output=True)

        git("init", "-b", "main")
        git("add", "scripts/lead/gate.sh", "apps/polyclave-app/ui/src/generated/proto.ts")
        git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
            "commit", "-m", "fixture")
        git("branch", "candidate")
        for tool in ("cargo", "npx", "npm", "git"):
            script = self.bin / tool
            script.write_text("""#!/bin/sh
case "${0##*/} $*" in
    'git '*'diff --stat '*) [ "$FAIL" != stat ] || exit 12; exec "$REAL_GIT" "$@" ;;
    'git '*) exec "$REAL_GIT" "$@" ;;
    'cargo fmt '*) check=fmt ;;
    'cargo clippy '*) check=clippy ;;
    'cargo test '*generated_types_match_source_control)
        check=proto
        if [ "$FAIL" = dirty ]; then echo change >> apps/polyclave-app/ui/src/generated/proto.ts; fi
        if [ "$FAIL" = missing ]; then echo 'test result: ok. 0 passed; 0 failed;'; exit 0; fi
        echo 'test result: ok. 1 passed; 0 failed;' ;;
    'cargo test --locked --workspace')
        check=workspace
        echo 'test result: ok. 3 passed; 0 failed;'
        if [ "$FAIL" = workspace ]; then echo 'test fixture ... FAILED'; fi ;;
    'npx '*tsc*) check=tsc ;;
    'npm run build') check=build ;;
    'npm run test:browser') check=browser; echo 'fixture ok' ;;
    *) exit 14 ;;
esac
echo "$check" >> "$HOME/calls"
if [ "$FAIL" = "$check" ] || [ "$FAIL" = all ]; then exit 17; fi
exit 0
""")
            script.chmod(0o755)
        self.env["REAL_GIT"] = shutil.which("git")

    def gate(self, failure="", branch="candidate"):
        return subprocess.run([self.script, branch, failure or "success"],
                              capture_output=True, text=True, cwd=self.root,
                              env=dict(self.env, FAIL=failure), timeout=20)

    def test_green_and_reused_worktree(self):
        for _ in range(2):
            proc = self.gate()
            self.assertEqual(proc.returncode, 0, proc.stderr)
            for text in ("FMT_OK", "CLIPPY_OK", "passed 3 failed 0", "PROTO_CONSISTENT",
                         "TSC_OK", "BUILD_OK", "browser exit=0 ok=1"):
                self.assertIn(text, proc.stdout)

    def test_any_failed_check_survives_a_successful_last_command(self):
        for failure in ("fmt", "clippy", "workspace", "proto", "dirty", "missing",
                        "tsc", "build", "browser", "stat"):
            with self.subTest(failure=failure):
                proc = self.gate(failure)
                self.assertNotEqual(proc.returncode, 0, proc.stdout)
                self.assertIn("browser exit=", proc.stdout)
                if failure in ("proto", "missing", "dirty"):
                    self.assertNotIn("PROTO_CONSISTENT", proc.stdout)
                if failure == "workspace":
                    self.assertIn("test fixture ... FAILED", proc.stdout)

    def test_full_summary_even_after_multiple_failures(self):
        proc = self.gate("all")
        self.assertNotEqual(proc.returncode, 0, proc.stdout)
        for text in ("FMT_FAIL", "CLIPPY_FAIL", "WORKSPACE_FAIL", "PROTO_FAIL",
                     "TSC_FAIL", "BUILD_FAIL", "browser exit=17 ok=1"):
            self.assertIn(text, proc.stdout)

    def test_setup_failure_does_not_fall_back_to_the_shared_checkout(self):
        proc = self.gate(branch="no-such-branch")
        self.assertNotEqual(proc.returncode, 0)
        self.assertFalse((self.root / "calls").exists())


if __name__ == "__main__":
    unittest.main()
