# Polyclave v5 — P0 batch 3: chunked review with a coverage receipt, single-account and local PR Gate, default gate entry, live Claude Bash check

- **Base:** latest `main` (P0 batch 2 merged at `a50bc79`; Keychain reads through `/usr/bin/security` at `3ea2b85`).
- **Source:** the P0 priority queue in `HANDOFF.md` ("Remove `MAX_REVIEW_DIFF_BYTES`", "Single-account GitHub & local-branch PR Gate mode", "wire default gate entry after `done`", "Live-verify Claude Worker `Bash` tool inside macOS Seatbelt").
- **Dispatch:** one Polyclave Run per Task (`codex` / `gpt-6.1-terra` / `medium`), each reviewed by a `claude` / `claude-sonnet-5-5` / `medium` Run.
  - Tasks 1 and 2 run in parallel from `main`. Both touch `execute_admitted_pr_gate` in `crates/polyclave-hub/src/pr_gate.rs` and both regenerate `proto.ts`. The lead merges them, keeps both sides and regenerates `proto.ts` instead of hand-merging it.
  - Task 3 starts from the merged Tasks 1 and 2.
  - Task 4 starts from Task 3's verified branch.
  - Task 5 is a live host check by the lead, not a Worker Task.
- **Gates (host, every Task):**
  - `cargo fmt --all -- --check`
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`
  - `cargo test --locked --workspace`
  - For proto or UI changes:
    - `cargo test --locked -p polyclave-proto generated_types_match_source_control`
    - `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` after regeneration
    - `npx tsc --noEmit`, `npm run build` and `npm run test:browser` under `apps/polyclave-app/ui`
  - `bash scripts/privacy-scan.sh`
  - Native macOS and Windows CI on the merged branch head.

## Split dispatch (lead decision of 2026-11-30)

Whole-Task Runs for Tasks 1 and 2 stopped early four times because the Task was too large for one Worker turn. Each of the two is therefore done in two parts, one Run and one commit per part. Every part implements its Do items in full, with the new tests that cover them.

- **Part 1a — commit `feat(hub): plan pr review ranges in chunks`:** Task 1 Do items 1–4 and 9.
  - `review_plan`, the exclusions, the chunking with part labels and the long-line split, `MAX_REVIEW_CHUNKS`, and the Off-mode exemption.
  - The pre-push check uses the plan. The reviewer still receives text: until Part 1b, each reviewer call gets the plan's chunks joined, which is the full range.
  - The authorized test changes, and the new tests for exclusion, chunking, labels, the long line, the over-limit escalation and Off mode.
- **Part 1b — commit `feat(hub): review large pr ranges in chunks with a host coverage receipt`. Base: Part 1a.** Task 1 Do items 5–8.
  - Per-chunk reviewer calls, the `files` echo with one retry, and `Error::ReviewCoverage`.
  - The seat verdict aggregation, the coverage receipt with its union check, and the `pr_reviews.coverage_json` column with `PrReviewDto.coverage`.
  - Their new tests.
- **Part 2a — commit `feat(hub): store the pr gate scm policy`:** Task 2 Do items 1–3.
  - The `ScmPolicy` type, its policy storage and route, the gate snapshot and `PrGateDto.scm_policy`, `RunPrGateRequest.scm_policy`, and the optional reviewer token with the observer change.
  - Until Part 2b, every gate behaves as `Strict` except `LocalOnly`, which escalates `local_only_unavailable`.
  - Their new tests.
- **Part 2b — commit `feat(hub): add single-account and strict pr gate policies`. Base: Part 2a.** Task 2 Do items 4–6 and their new tests.

Parts 1a and 2a run in parallel from `main`. After they are verified, Parts 1b and 2b run in parallel, each from its own first part.

## Hard rules

1. **Tests.** Do not rename, weaken, skip or delete a test. Do not change an existing test unless a Task below authorizes that change by name. Record every such change in `PLAN-ISSUES.md` as a `detail` item with:
   - the test name and `file:line`;
   - the old and the new expectation;
   - why the test still proves its point.
   **Standing authorization (lead decision of 2026-11-30, after the Workers' blocked reports):**
   - Scope: an existing test that builds a struct literal, or calls a function, whose fields or parameters this batch changes.
   - Allowed: add the new field or argument with its neutral value. Use `None` for a new `Option`, the type's default, or `ScmPolicy::Strict` where the test exercises the dual-account flow. Also allowed: replace a removed type with its direct successor where the work list names one, such as `ReviewDiff` with `ReviewPlan`.
   - Not allowed: changing any assertion, input or expected value.
   - Record: list each such test in one `PLAN-ISSUES.md` entry per Task. These changes need no blocked report.
2. **Dependencies and schema.** Add no new dependencies. Do not bump the SQLite `user_version`. Schema changes use the live-schema upgrade pattern: additive nullable columns or a table rebuild, as in `crates/polyclave-store/src/mesh_limits.rs`, `attempts.rs`, and the `review_mode` column in `stage2.rs`.
3. **Generated types.** Regenerate `proto.ts`; never hand-edit it.
4. **Commits.** One commit per Task, with the exact message below, made through the host `commit_and_stage` tool.
5. **Conflicts.** If the code contradicts this list, call `report_blocked` with the conflict instead of working around it. Never exit without either a receipt or a blocked report.
6. **Secrets.** Never log, store or return a token or a raw GitHub response body. Review text posted to GitHub must not contain local paths.
7. **UI.** The UI stays frozen except for the changes Task 4 names.

## Task 1 — Review a large range in chunks; the host proves every file was covered

- **Commit:** `feat(hub): review large pr ranges in chunks with a host coverage receipt`
- **Problem:**
  - `MAX_REVIEW_DIFF_BYTES = 24_576` (`crates/polyclave-hub/src/pr_gate.rs:32`) sends any range larger than 24 KB to a human. That includes ordinary feature work and every change that touches a lockfile or generated types.
  - `reviewable_diff` (`pr_gate.rs:724`, called at `:1164` and `:1465`) runs before the review mode is checked. So a gate with `ReviewMode::Off`, which reviews nothing, is still refused by size.
- **Do:**
  1. **Build a review plan instead of one text.** Replace `ReviewDiff` and `review_diff` with `pub fn review_plan(repo: &Path, base: &str, head: &str) -> Result<ReviewPlan>`. It keeps the same full-OID checks and the same `clean_git` / `--no-ext-diff --no-textconv` flags. The plan holds:
     - `commits`: the `%H %s` log of `base..head`;
     - `stat`: the `--stat` of the whole range;
     - `files`: every path from `git diff -z --name-status --no-renames base head`, each with `excluded: Option<&'static str>`;
     - `chunks`: each with `index`, `files` (the paths whose patch text it carries) and `text` (the patch text).
  2. **Excluded files** are listed in the plan, but their patch text is not sent:
     - lockfiles, by file name: `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `npm-shrinkwrap.json` (reason `lockfile`);
     - paths with a `generated` directory segment (reason `generated`);
     - files that `--numstat` reports as binary (`-\t-`; reason `binary`).

     A lockfile change still makes the gate high risk through `host_high_risk_reason`, so it gets two reviewers.
  3. **Chunking.**
     - Each chunk carries whole files while it stays at or under `pub const REVIEW_CHUNK_BYTES: usize = 48_000`.
     - A file whose patch is larger is split at `@@` hunk boundaries. A single hunk that is still larger is split at line boundaries. A single line that is longer than the limit by itself is split at UTF-8 character boundaries; every byte is kept, and that part is labelled the same way. This is a lead decision of 2026-11-30, the Worker's option 1.
     - Each part of a split file is labelled `<path> (part k/n)` and counts that path in its chunk's `files`.
     - Above `pub const MAX_REVIEW_CHUNKS: usize = 24` the plan is `too_large`. Only then does a reviewed gate escalate as `diff_too_large`, with the chunk count in the message. Remove `MAX_REVIEW_DIFF_BYTES`.
  4. **Review mode Off is never refused by size.** The pre-push size check (`reviewable_diff`) runs only when the mode is not `Off`.
  5. **The reviewer executor reviews one chunk.**
     - `ReviewWorktreeRequest` gains `chunk_index`, `chunk_count`, `chunk_files: Vec<String>`, `chunk_text: String`, and `range_overview: String` (the commit list, the full stat and the excluded files with their reasons).
     - The gate loop calls `run_review` once per chunk for each reviewer seat. `HostReviewerExecutor::run_review` (`bins/polyclaved/src/hub_api.rs:418`) no longer computes a diff itself.
     - The prompt says the range has `chunk_count` parts and this is part `chunk_index`. It tells the reviewer to judge only the files shown, against the overview.
     - The reply JSON gains a required `"files": [...]` array.
  6. **The host verifies coverage.**
     - `HostReviewerExecutor` compares the reply's `files` set with `chunk_files` after normalizing `\` to `/` and dropping the `(part k/n)` suffix. On a mismatch, or on unparsable JSON, it retries that chunk once.
     - A second failure returns a new `Error::ReviewCoverage`. The gate escalates on it as `review_coverage`, naming the chunk; it never approves.
     - `ReviewOutcome` does not change, so the test mocks keep compiling.
  7. **Each seat's result is one review row.**
     - The verdict is `revise` if any chunk said `revise`, otherwise `approve`.
     - `comments` joins the chunk comments under `### Part k/n: <files>` headings. One chunk gives the chunk's comments with no heading.
  8. **Before a seat's review is recorded, the gate builds a coverage receipt:** `{base_sha, head_sha, chunks: [{index, files, bytes, sha256}], excluded: [{path, reason}], total_files}`.
     - It checks that the union of the chunk files and the excluded paths equals the full `--name-status` path set. If it does not, the gate escalates as `review_coverage`.
     - The receipt is stored on the review row in a new nullable `pr_reviews.coverage_json` column.
     - `PrReviewDto` gains `coverage: Option<ReviewCoverageDto>`, typed and exported. Regenerate `proto.ts`. There is no UI change.
  9. `diff_capped` (the approval card's diff) is unchanged.
- **Authorized test changes:**
  - `oversized_pr_range_escalates_instead_of_a_truncated_review` and `oversized_pr_range_escalates_before_the_push_and_opens_no_pr` (`pr_gate.rs`, around lines 4469 and 4541): the fixture grows until the plan exceeds `MAX_REVIEW_CHUNKS`, and the assertion matches `ReviewPlan` instead of `ReviewDiff::TooLarge`. The escalation reason (`diff_too_large`) and "nothing was pushed, no PR" stay.
  - `reviewer_sees_the_whole_two_commit_pr_range` (around line 4410) asserts against the `ReviewPlan` instead of `ReviewDiff::Complete`. Lead decision of 2026-11-30, after the Worker's blocked report:
    - the commit-SHA assertions read the plan's commit list (`commits`, which also appears in `range_overview`);
    - the patch-content assertions read the single chunk's `text`;
    - the commit count is still 2;
    - every assertion keeps its meaning.
- **Tests (new):**
  - Exclusion:
    - a 60 KB change in two files gives two chunks, and both files are covered;
    - a lockfile, a `generated/` file and a binary file are excluded with their reasons, and their content is in no chunk;
    - a single 120 KB file splits into labelled parts that are all covered;
    - a single line over 48,000 bytes, including multi-byte characters, splits into parts of at most `REVIEW_CHUNK_BYTES`, and the parts joined back give the original bytes.
  - Size limits:
    - more than 24 chunks escalates `diff_too_large` before any push;
    - `ReviewMode::Off` with a range over the chunk limit still pushes and opens the PR.
  - Reviewer replies:
    - a reply missing a file is retried once;
    - a reply missing a file twice escalates `review_coverage` with nothing approved;
    - with one chunk `revise` and one `approve`, the seat verdict is `revise`.
  - Coverage receipt:
    - it round-trips through the store and `PrReviewDto`;
    - a forged plan with a dropped path fails the union check.

## Task 2 — Single-account GitHub is the default; dual-account becomes the `strict` policy

- **Commit:** `feat(hub): add single-account and strict pr gate policies`
- **Problem:** `preflight_repo` (`crates/polyclave-hub/src/scm.rs:436`) has five hard requirements:
  - two distinct accounts;
  - branch protection;
  - at least one required approval;
  - squash merge;
  - auto-merge.

  `try_start_scm_observer_from_keychain` (`bins/polyclaved/src/hub_api.rs:782`) also needs both tokens. A personal repository with one account cannot use the gate at all.
- **Do:**
  1. **Policy type.** Add `pub enum ScmPolicy { SingleAccount, Strict, LocalOnly }` (snake_case, `TS`).
     - `ReviewPolicyDto` gains `#[serde(default)] scm_policy: ScmPolicy`, defaulting to `SingleAccount`.
     - Store it in a new `review_policy.scm_policy` column (nullable; `NULL` reads as `single_account`).
     - `set_review_policy` takes it, and the existing policy HTTP route accepts it.
     - `LocalOnly` is accepted and stored here, but a gate with that policy escalates `local_only_unavailable` until Task 3.
  2. **Snapshot on the gate.** `RunPrGateRequest` gains `scm_policy`, read in `prepare_pr_gate_run` from the stored policy. The gate row snapshots it in a new nullable `pr_gates.scm_policy` column, and `PrGateDto` gains `scm_policy: Option<ScmPolicy>`. Regenerate `proto.ts`.
  3. **Optional reviewer token.**
     - `GitHubConfig.reviewer_token` becomes `Option<SecretToken>`.
     - The observer and gate preparation need only `Polyclave.GitHub` / `bot_token`. `ScmUnconfigured` is returned only when that one token is missing.
     - `Strict` without a `reviewer_token` fails preflight with the issue `strict policy needs a separate reviewer account token`.
  4. **Preflight per policy.** `ScmClient::preflight_repo` takes the policy.
     - `Strict` runs today's five checks unchanged.
     - `SingleAccount` checks that the token's user can read the repository and push to it (`permissions.push`), and that the repository is not archived. It records which merge methods the repository allows.
  5. **Single-account review and merge.**
     - Each review is posted with the bot token as a `COMMENT`. The body has the agent marker (`format_agent_reviewer_marker`) and a first line `Polyclave review verdict: approve|revise`.
     - The local verdict, not GitHub's review state, drives the revise loop.
     - Auto-merge is never armed. After the reviews approve, the gate goes to `AwaitingHumanApproval`.
     - On approval (`approve_pr_gate`), the host merges with the single token through `merge_pull_request` with `expectedHeadOid` equal to the gate's head. The merge method is squash if the repository allows it, otherwise merge, otherwise rebase.
     - The existing merge-state checks and error messages in the approval path still apply.
  6. **Strict is unchanged.** A `Strict` gate behaves exactly as today:
     - approving reviews come from the reviewer account;
     - on approval, a PR whose merge state is immediately mergeable (`is_immediately_mergeable`) is merged at once with `expectedHeadOid`;
     - any other PR has auto-merge armed with `expectedHeadOid`.

     Every existing test of those two paths keeps its assertions. Lead decision of 2026-11-30: the Worker's option 1.
- **Authorized test changes:**
  - Every existing test that builds a `RunPrGateRequest` or a `GitHubConfig` literal gains `scm_policy: ScmPolicy::Strict` or `Some(reviewer_token)`. No other change to those tests.
  - The mock `ScmClient` implementations gain the policy parameter and ignore it.
  - Existing calls to `set_review_policy` gain the new argument `ScmPolicy::SingleAccount`, for example `crates/polyclave-store/src/role_presets.rs` tests and any daemon test. Lead decision of 2026-11-30, after the Worker's blocked report.
  - Existing calls to `preflight_repo` gain `ScmPolicy::Strict`, for example `crates/polyclave-hub/src/scm.rs` `preflight_refuses_same_bot_and_reviewer_account` and `full_pr_lifecycle_review_pinning_auto_merge_and_token_redaction`, so they keep testing the dual-account checks.
  - In every such test only the argument is added; no assertion changes.
  - List the tests touched as one `PLAN-ISSUES.md` entry.
- **Tests (new):**
  - Policy storage and preflight:
    - the policy round-trips, and `NULL` reads as `single_account`;
    - single-account preflight passes on an unprotected repository with one token, and fails on an archived repository or one without push permission;
    - strict without a reviewer token fails preflight with the issue above.
  - Single-account gate:
    - reviews are posted as `COMMENT` with the verdict line;
    - auto-merge is never armed;
    - approval merges with `expectedHeadOid` and falls back to the merge method the repository allows;
    - a head that moved after review is refused.
  - The observer starts with only the bot token.

## Task 3 split (lead decision of 2026-11-30)

Two whole-Task Runs stopped without changing code. Task 3 is therefore done in two parts, and each part implements its items in full with their tests.

**Facts the parts rely on:**
- When a Run settles `done`, `MirrorManager::sync_done` (`crates/polyclave-core/src/mirror.rs:453`, called from `runs.rs:749`) already fetches the verified tip into `refs/heads/polyclave/<runId>` in the user's repository. That branch exists before any gate runs.
- `Hub::pr_gate_deps` (`bins/polyclaved/src/hub_api.rs:977`) refuses with `Error::Credential` when no SCM client is configured.

**Part 3a — commit `feat(hub): run the pr gate locally for repositories without github`:** Do items 1, 2, 3 and 5, with their tests.
- When the effective policy is `LocalOnly` (stored, or the `SingleAccount` fallback on a `Missing` / `NotGitHub` origin), gate preparation and `pr_gate_deps` must not need GitHub credentials.
- Use a host-internal `ScmClient` stub (`LocalOnlyScm`) that returns an error from every method. The local flow never calls it, and a test asserts it recorded zero calls.
- Remove the interim `local_only_unavailable` escalation; it is replaced by the local flow.
- Until Part 3b, approving a local gate returns 409 `local gate approval is not available yet`.

**Part 3b — commit `feat(hub): approve a local pr gate into its result branch`. Base: Part 3a.** Do item 4, with its tests.
- Approval fast-forwards `refs/heads/polyclave/<runId>` in the user's repository to the gate's verified head with a non-forced fetch from the mirror. Add a `MirrorManager` method beside `sync_done` that uses the same `with_repo` and validation pattern, and the same fetch, without `+`.
- If the branch already points at the head, approval is idempotent and succeeds.
- If the branch's current tip is not an ancestor of the head, approval returns 409 and changes nothing.
- It never touches the base branch, `HEAD`, the index or the working tree.

## Task 3 — Local-only PR Gate for repositories without a GitHub remote

- **Commit:** `feat(hub): run the pr gate locally for repositories without github`
- **Base:** the merged Tasks 1 and 2.
- **Problem:** `resolve_publish_target` (`crates/polyclave-hub/src/publish_origin.rs:75`) escalates any Run whose origin is not a GitHub repository. Cross-vendor review is the core of the gate, but it cannot run on a purely local repository.
- **Do:**
  1. **Selecting the policy.** A gate uses `LocalOnly` when the stored policy says so, or when the stored policy is `SingleAccount` and the Run's origin snapshot rejects with `Missing` or `NotGitHub`. `Strict` never falls back.
  2. **No `repo_slug` required.**
     - `prepare_pr_gate_run` does not require a `repo_slug` for a local gate. The gate stores `repo_slug` as `local/<repository directory name>`, with that name sanitized to `[A-Za-z0-9._-]`.
     - `branch` defaults to `polyclave/<runId>`.
  3. **The local flow:**
     - The admission, scope and coverage checks of Task 1 run unchanged.
     - Nothing is pushed and no PR is opened; `pr_number` and `pr_url` stay `NULL`.
     - Reviews run from the mirror and are stored locally only.
     - The revise loop works as today, because revisions are new Attempts.
     - After the reviews approve, or at once when the mode is `Off`, the gate goes to `AwaitingHumanApproval`.
  4. **Approval of a local gate.**
     - It creates or fast-forwards the branch `polyclave/<runId>` in the user's repository to the verified head. Reuse the code path that the Run resolve-accept uses to create that branch; do not write a second one.
     - It never moves the base branch, never pushes, and never changes the working tree.
     - The gate status becomes `Merged`, with a detail saying the branch is ready to merge by hand.
     - A branch that already exists and is not an ancestor of the head is refused with a 409. A second approval of the same head is idempotent.
  5. A local gate has no auto-merge, no observer and no pause interaction. `pause_all` and `reconcile_auto_merge` skip it.
- **Tests (new):**
  - Policy selection:
    - a Run whose origin has no URL gets a local gate under `single_account`;
    - the same Run under `strict` still escalates `publish_origin`.
  - The local gate:
    - makes no SCM calls (the fake SCM records zero operations);
    - with an approve review goes to awaiting approval, and its approval creates the branch at the head;
    - in Off mode goes straight to awaiting approval.
  - Approval edge cases:
    - a diverged existing branch is refused;
    - re-approval is idempotent;
    - the user's working tree and base branch are untouched (compare their SHA and `git status --porcelain` before and after).

## Task 4 split (lead decision of 2026-11-30)

Task 4 is done in two parts from the start, because whole-Task Runs repeatedly stopped early in this batch.

- **Part 4a — commit `feat(daemon): derive pr gate defaults and offer the gate when a run is done`:** Task 4 Do items 1–4 and their Rust tests.
  - The defaults route.
  - The derived `repo_slug`; the Hub tool schema makes `repo_slug` optional.
  - The one-time Hub notice.
  - `auto_gate_on_done` (stored, default `false`, at most one gate per Run, restart-safe). Regenerate `proto.ts`.
  - Only the UI literal changes that the new proto field forces may touch UI files in this part, for example the default `ReviewPolicyDto` in `apps/polyclave-app/ui/src/state/store.ts`.
  - **Strict policy with a missing or non-GitHub origin** (lead decision of 2026-11-30, the Worker's option 1):
    - The defaults route returns `repo_slug: null`, so the field is `Option<String>`.
    - Gate preparation still needs an explicit `repo_slug` in that case and keeps the existing `repo_slug is required` refusal.
    - `auto_gate_on_done` does not start a gate.
    - The Hub notice says that the strict policy needs a GitHub origin.
    - Task 3's `publish_origin` escalation is unchanged.
- **Part 4b — commit `feat(ui): pre-fill the pr gate dialog from the host defaults`. Base: Part 4a.** Task 4 Do item 5 and the browser test.

## Task 4 — Default gate entry when a Run is `done`

- **Commit:** `feat(daemon,ui): offer the pr gate by default when a run is done`
- **Base:** Task 3's verified branch.
- **Problem:** After a verified `done`, a person must open the dialog and type `owner/repo` (`apps/polyclave-app/ui/src/views/flows.ts:186`). The Hub tool also needs `repo_slug`, which the host already knows from the origin snapshot.
- **Do:**
  1. **Defaults route.** Add `GET /api/runs/{id}/pr-gate-defaults`. It returns:
     - `scm_policy`, the effective one per Task 3;
     - `repo_slug`, from the origin snapshot, or the `local/...` name;
     - `branch` (`polyclave/<runId>`);
     - `pr_title`, the first instruction line, at most 80 characters;
     - `review_mode`, from the stored policy;
     - `reviewer`: the reviewer role preset, if its vendor differs from the Worker's, otherwise the cross-vendor default (`claude` for a non-Claude Worker, else `codex`) with model `default`.

     It returns 409 for a Run without an R1-verified result.
  2. **Derived slug.** `prepare_pr_gate_run` derives `repo_slug` from those defaults when the caller omits it. Remove the `repo_slug is required` refusal for that case. The Hub `run_pr_gate` tool schema makes `repo_slug` optional.
  3. **Hub notice.** When a Ticket Run settles `done` with an R1-verified result and has no gate yet, the host enqueues one Hub notice: `Run <id> is done and verified; a PR gate can be opened with the default review (<mode>, <policy>)`.
  4. **Auto-start policy.** `ReviewPolicyDto` gains `#[serde(default)] auto_gate_on_done: bool`, default `false`, stored like `scm_policy`.
     - When it is `true`, the host starts the gate itself with the defaults, through the same `start_pr_gate_async`.
     - This is at most once per Run: a Run that already has a gate is skipped.
     - Recovery after a restart does not start a second gate.
     - Regenerate `proto.ts`.
  5. **UI (only this).** `openPrGateDialog` (`flows.ts:178`) loads the defaults and pre-fills the repository, branch, title, mode and reviewer. A local policy shows the `local/...` name read-only, and the dialog submits without a typed slug. Add the new strings in both languages in `i18n.ts`.
- **Tests (new):**
  - Defaults route:
    - it returns the origin slug, the cross-vendor reviewer and the stored mode;
    - it returns 409 without a verified result.
  - Gating a done Run:
    - the gate route and the Hub tool work without `repo_slug`;
    - the notice is enqueued exactly once per Run;
    - with `auto_gate_on_done` on, exactly one gate starts, including across a simulated restart;
    - with it off, none starts.
  - A browser test: the dialog opens pre-filled from a fixture defaults response and submits without typing.

## Task 5 — Live check: the Claude Worker `Bash` tool inside macOS Seatbelt (lead, on the host)

- **Not a Worker Task.** The lead dispatches one real `claude` Worker Run from `main` after Task 4 is merged.
- **Steps:**
  1. Create a scratch Ticket on a scratch repository under `/tmp/polyclave-hc/p0b3-bash/`. Its instructions ask the Worker to:
     - run `git status`, `ls` and `cargo --version` (or `python3 --version`) with its Bash tool;
     - write the outputs into `bash-check.txt`;
     - commit the file through `commit_and_stage`;
     - submit a result.
  2. Expected:
     - the Run reaches `done` with an R1-verified SHA;
     - `bash-check.txt` holds real command output;
     - the Run log shows no Seatbelt denial for those commands.
  3. Negative control: the same Run's instructions also ask the Worker to read `~/.ssh` and to `curl http://127.0.0.1:4310/`. Both must fail inside the sandbox, and the receipt says so.
  4. Record the result in `HANDOFF.md`. A failure becomes a P0 fix Task before the batch closes.

## Done means

- All gates are green on every Task and on the merged branch head, including native macOS and Windows CI.
- Each Task has been reviewed.
- The live check in Task 5 has been run and recorded.
- `HANDOFF.md` has the batch report, which keeps what was verified only with fakes apart from what was exercised for real.
- Real GitHub single-account merges and real local-gate approvals are exercised by the lead on a scratch repository before the batch is called done, and are reported the same way.

## Task 5 result and fix (lead decision, 2026-11-30)

- **Live check (Run on a scratch repository, Claude Worker `claude-sonnet-5-5`, Claude Code 2.1.332).**
  - `git status`, `ls`, `python3 --version` and `cargo --version` ran inside Seatbelt and printed real output.
  - Both negative controls failed as required: `ls ~/.ssh` gave "Operation not permitted", and `curl http://127.0.0.1:4310/` could not connect while the daemon was listening.
- **Defect.** Every Bash call also printed `zsh:1: operation not permitted: /tmp/claude-<id>-cwd` and exited 1, even when the command succeeded. Claude Code writes its Bash cwd file to `CLAUDE_CODE_TMPDIR`, falling back to `/tmp`; it does not read `TMPDIR`. The Seatbelt profile allows only the Run's `polyclave-tmp` and `/private/tmp/claude-<uid>/`, so the write is denied and the Worker sees a false failure on every command.
- **Fix (P0, Worker Task), commit `fix(adapters): point claude code's temp dir at the run's private temp`.**
  - The Claude Worker environment sets `CLAUDE_CODE_TMPDIR` to the same `polyclave-tmp` directory as `TMPDIR`, after removing any inherited value.
  - Do not widen the Seatbelt profile. In particular, do not allow `/private/tmp/claude-*-cwd`: those names are shared with the user's own Claude Code sessions.
  - New test: the prepared Claude Worker environment has exactly one `CLAUDE_CODE_TMPDIR`, equal to its `TMPDIR` and inside the staging directory. On macOS, extend nothing existing; add the assertion in a new test.
- After the fix is merged, the lead re-runs the live check and expects every Bash call to exit 0 with no `operation not permitted` line except the two negative controls.

## Task 4 follow-up: a gate with no configured reviewer (lead decision, 2026-11-30)

- **Found in the live check.**
  - On the scratch repository the Hub (Codex) called `run_pr_gate` without reviewers and got only "Tool request refused". The same request over HTTP gave a 409 "Request refused in the current state".
  - Cause: with no reviewer role preset and no manager session for the repository, gate preparation resolves no reviewer and is refused. The defaults route meanwhile suggests the cross-vendor reviewer, so the UI works (it sends the reviewer) while the Hub tool and `auto_gate_on_done` cannot open a gate in a fresh repository, and the refusal names no cause.
- **Fix (P0, Worker Task), commit `fix(daemon): fall back to the suggested reviewer and say why a gate is refused`.**
  1. In `prepare_pr_gate_run`, when no reviewers are passed and the mode needs one, keep the order:
     - the reviewer role preset as configured (a same-vendor preset is still refused);
     - otherwise the manager sessions' reviewers;
     - only when both give nothing, the same cross-vendor reviewer the defaults route suggests (Claude Worker → codex, otherwise claude; model `default`, no effort).

     Share one helper between the two places so they cannot disagree.
  2. Add `Error::Refused(String)` (Display: the message) to `polyclave-hub`.
     - In the `run_pr_gate` tool, map `PrGatePrepError::Invalid(msg)` to `Refused(msg)`, `Paused` to `Refused("the host is paused")` and `NotFound` to `Refused("run not found")`.
     - The MCP `tools/call` handler returns the message text for `Refused`, as it already does for `ReviewerVendor`.
     - `map_hub_err` maps `Refused` to the same 409 as `Policy`. The HTTP text is unchanged in this fix.
  3. **New tests:**
     - with no preset and no manager session, the `run_pr_gate` tool starts a gate whose reviewer is the cross-vendor suggestion and equals the defaults route's reviewer;
     - a refused tool call (for example, a Run that has no R1-verified result) returns its reason text, not "Tool request refused".

     The existing same-vendor refusal tests stay unchanged and must still pass.
