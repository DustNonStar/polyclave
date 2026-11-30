verdict: approve with nits

# Task 3 review (Claude Sonnet 5.5)

Scope: `git diff HEAD~2 HEAD`. Part 3b (HEAD) was read in full. Part 3a (HEAD~1) was checked through targeted diff reads (policy fallback, `LocalOnlyScm`, removed escalation, pause guards, tests), not line by line. I could not run cargo.

## Do items

1. Policy selection: the Missing/NotGitHub fallback to LocalOnly is in the 3a `hub_api.rs` diff and is limited to `SingleAccount`, so Strict does not fall back. I saw the match arms only; confirm on the host.
2. Slug: `local/<dir name>` with fallback `local/repo`; branch defaults to `polyclave/<runId>`. I did not inspect the sanitizer for `[A-Za-z0-9._-]`.
3. Local flow: `LocalOnlyScm` is used when `local` is true, so no SCM client or pusher is reached. Pause guards are bypassed with `!local`.
4. Approval: `bins/polyclaved/src/hub_api.rs:1200-1255` (`approve_local_pr_gate`) and `crates/polyclave-core/src/mirror.rs:473-520` (`publish_result_branch`).
5. Pause and reconcile: pause guards skipped for local gates in `pr_gate.rs` (3a). I did not confirm that `reconcile_auto_merge` skips local gates.

## Approval behaviour (3b)

- Never calls the SCM client or pusher: early return at `hub_api.rs:1182-1185`, before `pr_gate_deps`.
- Only the result ref is written: `update-ref` on a host-only staging ref in the mirror (`mirror.rs:494-498`) and a non-forced fetch `staged:dest` (no `+`, `mirror.rs:499`). Git itself refuses a non-fast-forward.
- Base branch, HEAD, index, working tree untouched (a fetch into a non-checked-out ref does not touch them).
- Diverged branch refused: up-front `merge-base --is-ancestor` (`mirror.rs:484-492`), backed by git's own fast-forward check.
- Idempotent: `AlreadyAtHead` (`mirror.rs:481`) and an early return for `Merged` (`hub_api.rs:1216`).
- Race between two approvals: both take the per-gate `auto_merge_locks` lock (`hub_api.rs:1208`); the second sees `Merged`. `with_repo` serialises per repository. A crash between the branch move and `set_pr_gate_status` is safe: the retry sees `AlreadyAtHead` and finishes.
- Branch checked out in the user's repo: `git fetch` refuses to update it, so the call fails, maps to `Invalid`, then 409. Fail-safe, but the message ("host could not publish the result branch") does not say the branch is checked out.

## Findings

1. **Medium - the diverged test never exercises a real ancestry check.** `mirror.rs:487-491` maps exit 1 and exit 128 both to "diverged". In both tests (`tests/git.rs`, `hub_api/tests.rs`) the user's tip exists only in the user's repo, not in the mirror, so `merge-base` fails with 128 (unknown object), not 1. Nothing covers a tip present in the mirror but not an ancestor of the head, or a user branch ahead of the head. Add a case with a mirror commit on a side line.
2. **Low - an unknown object or other 128 failure is reported as "diverged".** Safe (refusal, nothing changed) but misleading, and it hides a corrupted mirror. Consider reporting 128 as a command error.
3. **Low - a "foreign head" is only checked for existence in the mirror** (`mirror.rs:476-480`). There is no check that the head descends from `run.base` or the Run's attempt refs, so with no existing branch any mirror commit would be published. In practice `gate.head_sha` is the stored, verified head and must equal `expected_sha`, so this is defense in depth. Cheap fix: `merge-base --is-ancestor run.base head`.
4. **Low - no gate detail.** Do item 4 asks for `Merged` "with a detail saying the branch is ready to merge by hand". `PrGateDto` appears to have no detail field; the text goes only in a Hub notice (`hub_api.rs:1244-1252`), sent only when `hub_session_id` is `Some`. Record this as an intentional deviation in PLAN-ISSUES.md, or add a field.
5. **Low - `Error::Policy` for a stale SHA and for a wrong status** (`hub_api.rs:1214-1220`). If it does not map to 409, those refusals differ from the other approval refusals.
6. **Nit - approval does not reuse the resolve-accept path.** The split section authorised a new `MirrorManager` method beside `sync_done`; it duplicates about 10 lines of it. Acceptable.
7. **Nit - a hard crash between `update-ref` and `update-ref -d` leaves `refs/polyclave-publish/<id>` in the mirror.** Harmless; the next call overwrites it.
8. **Nit - the "strict still escalates `publish_origin`" test.** I did not find it in the diff sections I read; confirm it exists in 3a.

## Existing tests and PLAN-ISSUES.md

- `local_only_gate_is_snapshotted_and_escalates_before_scm` was changed in 3a (local expectation, `src/local.txt`) and in 3b (only the expected 409 text, `pr_gate.rs` near line 5362). Both are recorded in PLAN-ISSUES.md, and the zero-SCM-ops assertion is kept. This matches the diff.
- The 3b PLAN-ISSUES.md entry has the why, the decision and both test names.

## Tests

- `local_gate_approval_fast_forwards_only_the_result_branch` covers fast-forward to a revision, idempotence, unchanged main, symbolic HEAD and `status --porcelain`, the diverged refusal (see finding 1) and a head the mirror does not hold.
- `local_gate_approval_moves_only_the_result_branch_and_is_idempotent` covers a stale SHA, a diverged branch (gate stays awaiting approval), the successful approval, re-approval and the user's state, using an uncommitted scratch file.
- Not covered: a checked-out branch, a missing branch in the hub test, two concurrent approvals, and a pause or reconcile run with a local gate.
