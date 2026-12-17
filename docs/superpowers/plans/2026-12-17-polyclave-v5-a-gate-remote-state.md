# A-class follow-up · `a-gate-remote-state`: intent-bound readback, late checks and stale review guards

**Why (user, 2026-12-17).** A-class follow-up group "gate remote state" from `docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md`: "优先修复与验收" item 1 and rows R52, R54, R55, S5a-C53, S4-C78, S4-C11 in "交付、清理与存储". Tracking keys and acceptance come from `docs/superpowers/plans/v5/57-tracks.csv` and `57-members.csv`. Line numbers in the review are at `ff32a8d`; re-locate them on main `3f2056b`. R54 and R55 share one root cause (one fix, one Task).

**Starting point.** main `3f2056b`. R54/R55: a remote readback must be bound to the revoke/pause intent version current when the read started (scm_observer.rs ~409–460, pr_gate.rs ~6654–6685, stage2.rs ~2541–2549 at ff32a8d). A readback started before a newer intent must not clear or settle that newer intent; revoke uncertainty stays until a read taken under the current intent version confirms it. The store's guarded transitions (S5a-C53) already hold; fix the callers. R52: after auto-merge is armed, keep re-checking Polyclave's required checks on the same SHA (scm_observer.rs ~396–404, 581–598; pr_gate/ci.rs ~45–63 at ff32a8d): a late required check is waited for; a successful rerun replaces an earlier failure of the same check; an optional check does not block default approval; GitHub branch protection stays in force and host checks never replace it. S4-C78: after finding or creating the PR (pr_gate.rs ~4128–4144, 4188; scm.rs ~1575–1609), re-read remote head SHA and PR state before submitting the review; a moved head or closed PR refuses the stale review. S4-C11: on restart, a reused review receipt (hub_api.rs ~2921–2932; pr_gate.rs ~3191–3195; pr_gate/candidate.rs ~149–184) must be compared offline with the current required reviewer seats of the same mode; a seat added since then means stop with a clear reason, never re-run a model review automatically (no model spend on restart).

## Dispatch

New Ticket, budget 5 Runs (three Workers, one review, one fix). Workers `agy` / `gemini-4-hydrogen-medium` / medium. Review `mcode` / `MiniMax-M4` (explicit; mcode "default" is M3.1-Flash), `reasoning_effort: high`, `review_only`. Branch `lead/a-gate-remote-state` from main `3f2056b`. Worker sandboxes cannot run cargo: the host gate runs fmt and checks; send the early check line after Task 1; post the ready line when macOS and Windows CI are green. Every commit carries the Gemini co-author line from AGENTS.md rule 6. Use isolated SCM fakes; no real GitHub. No UI item is expected; if one appears, add a browser test.

### Task 1 · R54 + R55 — bind remote readback to the current revoke/pause intent

Commit: `fix(hub): bind remote readback to the current revoke intent`

Allowed paths: `crates/polyclave-hub/src/scm_observer.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-hub/src/pr_gate/tests.rs`, `crates/polyclave-store/tests/store.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. A remote readback must be bound to the revoke/pause intent version that was current when the read started. A readback that started before a newer intent must not clear or settle that newer intent; revoke uncertainty stays until a read taken under the current intent version confirms it.
2. Keep the store's guarded transitions (S5a-C53); fix the callers.

**Acceptance through the real path.** With an isolated SCM fake (no real GitHub), a stale readback started before a newer pause intent does not clear that intent through the observer poll (not the store function alone). The test must fail on main `3f2056b`. Name any existing test changed in the commit body with the reason.

### Task 2 · R52 — re-check required checks after auto-merge is armed

Commit: `fix(hub): recheck armed gates when required checks arrive or rerun`

Allowed paths: `crates/polyclave-hub/src/scm_observer.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/ci.rs`, `crates/polyclave-hub/src/pr_gate/tests.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/tests/store.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. After auto-merge is armed, keep re-checking Polyclave's required checks on the same SHA: a late required check is waited for; a successful rerun replaces an earlier failure of the same check and the merge proceeds; a check declared optional does not block default approval.
2. GitHub's own branch protection stays in force; host checks never replace it.

**Acceptance through the real path with an isolated SCM fake.** After arming, a late required check holds the merge; a successful rerun replaces a historical failure and the merge proceeds; an optional check does not block. Each test must fail on main `3f2056b`. Name any existing test changed in the commit body with the reason.

### Task 3 · S4-C78 + S4-C11 — stale review refusal and offline reused-receipt check

Commit: `fix(hub): guard stale reviews and compare reused receipts offline`

Allowed paths: `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/candidate.rs`, `crates/polyclave-hub/src/scm.rs`, `crates/polyclave-hub/src/pr_gate/tests.rs`, `bins/polyclaved/src/hub_api.rs`, the hub_api test modules, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/tests/store.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. S4-C78: after finding or creating the PR, re-read the remote head SHA and PR state before submitting the review; a moved head or closed PR refuses the stale review.
2. S4-C11: on restart, a reused review receipt must be compared offline with the current required reviewer seats of the same mode. A seat added since then means stop with a clear reason; never re-run a model review automatically (no model spend on restart).

**Acceptance through the real path with an isolated SCM fake.** A PR head that moves between create/find and review submission refuses the stale review. A restart with a newly required reviewer seat stops instead of reusing the old receipt and starts no model Run. Both tests fail on main `3f2056b`. Name any existing test changed in the commit body with the reason.

### Not in this job

Other A-class groups; real GitHub; remote JobBranch features; UI changes unless an item requires one (then add a browser test).
