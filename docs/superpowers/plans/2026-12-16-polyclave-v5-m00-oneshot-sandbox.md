# M00 · `m00-oneshot-sandbox`: run ACP one-shot reviewers and council seats under Seatbelt

**Why (merge reviewer, 2026-12-16; user: "Send to the lead").** The m00-mcode-perm real check (`HANDOFF.md`, 2713963) showed that `permissionMode=default` does not hand every tool to Polyclave. mcode 0.8.8 still allows "non-deletion" commands itself, without `session/request_permission`. Its fast-allow set (`Pes`, chunk-4MUSMSAM.js) includes `cat`, `sed`, `find`, `grep`, `git`, `gh`, `bash`, `sh`, `npm`, `npx`, `cargo`, `make`, `kill`, `mkdir`, `touch`, `tar`, `sqlite3` and `printenv`. In the real PR Gate review gc885aea5 the first `bash` call was denied by DenyAll, and the next ones (`git diff`, `git grep`, `echo`) ran without asking.

Hub, Worker and Reviewer Runs are inside Seatbelt, so this is contained there. The one-shot path is not:

- `OneShotCliModelProvider` (`bins/polyclaved/src/hub_api.rs`) runs agy and mcode through `run_acp_one_shot`, which calls the bridge directly with no Seatbelt.
- It serves the PR Gate reviewer and council seats. For council seats (`resolve_council_participants`, `resolve_policy_council_participants`) the workdir is the user's own `repo_cwd` checkout.
- Codex one-shots pass `--sandbox read-only`; agy and mcode have nothing equivalent.

So an agy or mcode reviewer or council seat runs as the user: it can read any file the user can, run `git` / `gh`, and write into the user's checkout through commands mcode treats as safe. Until this job merges, mcode stays out of PR Gate reviewer and council seats.

## Tasks

New Ticket, budget 4 Runs (two Workers, one review, one fix). Workers `mcode` / `MiniMax-M4`, reasoning effort `max`; review `agy` / `gemini-4-hydrogen-medium`, `review_only` (user, 2026-12-16). Branch `lead/m00-oneshot-sandbox` from the latest `main`. Every commit carries its AI co-author trailer (MiniMax: name only, in the body).

### Task 1 · Seatbelt for ACP one-shots, fail closed

Commit: `fix(hub): run agy and mcode one-shot reviews under Seatbelt`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, the hub_api test modules, `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-adapters/src/claude.rs` (Seatbelt profile only), `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/src/lib.rs` (exports only), `crates/polyclave-adapters/tests/acp_bridge.rs`, the fake mcode/agy fixtures, `HANDOFF.md`.

1. `run_acp_one_shot` launches the agent through the host's `WorkerIsolation` (Seatbelt on macOS), with the same read-only reviewer confinement a `review_only` Run gets: read the workdir, write only the Hub home, the mcode launcher marker dir (`mcode_active_dir`) and a per-call scratch temp dir; network for the vendor's API as Reviewer Runs have it; no write to the workdir or anywhere else in the user's home.
2. Reuse the existing reviewer profile (`mcode_acp_reviewer` and the agy reviewer path build one); do not write a new hand-made profile when the existing one fits. Say in the report which one you used.
3. Fail closed: where no isolation is available (no `sandbox-exec`, other platforms without an isolation implementation), an agy or mcode one-shot is refused with an error that names the missing isolation. It never runs unconfined.
4. Do not change the codex, claude or dsh one-shots. Record in `HANDOFF.md` what confines each of them today (flags or none).

**Acceptance through the real path (host-only tests allowed, mark them).** A test drives a one-shot review on the fake mcode (`/bin/sh` wrapper that `exec`s a differently named script, long-lived helper child) through `OneShotCliModelProvider` under the real Seatbelt. The fake, without asking, tries to (a) write a file into the workdir, (b) write a file outside every allowed dir, (c) read a marker file placed in a temp "home" outside the workdir. All three must fail, the review text must still come back, and the helper child must be reaped. Running the same test with isolation turned off must fail it. A second test shows the refusal when isolation is unavailable.

### Task 2 · council seats read a snapshot, not the live checkout; clear error for a rerun gate

Commit: `fix(hub): give one-shot council seats a read-only snapshot and refuse per_run gate reruns cleanly`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, the hub_api test modules, `crates/polyclave-hub/src/council.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `HANDOFF.md`.

1. Council seats on agy and mcode run with a workdir that is a detached, read-only worktree or export of the repo at its current HEAD (as the PR Gate reviewer already gets), not `repo_cwd`. Remove it when the seat finishes or is cancelled.
2. `POST /api/pr-gates/<run>/run` on a run whose per_run gate already exists and is escalated returns 409 with a message that says per_run gates cannot be rerun and names the gate, instead of 500 `internal`.

**Acceptance.** A council test with an mcode seat shows its workdir is not `repo_cwd` and the snapshot is gone after the seat ends. An HTTP test for the second gate run expects 409 and the message. Each fails without its change.

### Task 3 · real check (merge reviewer, host)

After the merge: rebuild and restart the daemon, then one real mcode PR Gate review and one real council with an mcode seat on MiniMax-M4, in the scratch repo. mcode's runtime log must show the commands it ran, and each attempt to write or to read outside the workdir must have failed under Seatbelt. Record the result in `HANDOFF.md` and spec 31. Only then may mcode be a PR Gate reviewer or council seat.
