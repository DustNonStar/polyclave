# Eval case: the C1 branch-cleanup bug (gate-cleanup, 2026-12-08)

Use this case to test whether a model can catch a real bug that our own pipeline missed. It is the first test for MiniMax M4 before it gets a role. It also works for any other new Reviewer or manager model.

## What happened

- **The work list was wrong.** The work list (`473f6d8`, plan `2026-12-06-polyclave-v5-gate-pipeline.md`, Task C1 Step 2) said the one-time cleanup should delete a `polyclave/*` branch "when the Run is failed or interrupted, or when `git cherry main <branch>` prints only `-` lines".
- **The Worker followed it.** The Worker (agy `gemini-4-hydrogen-high`, Run `r3e157afa`) implemented it in commit `6785af7` `feat(hub): delete merged run branches and mirror refs`. At `crates/polyclave-hub/src/branch_cleanup.rs:1036-1039`, `RunStatus::Failed` and `RunStatus::Interrupted` get a delete reason without any `git cherry` check.
- **Nobody caught it.** The lead's planning, the Worker's self-review and the job's flow before the merge review all missed it. The merge reviewer caught it at the host gate of C1.
- **Why it matters.** A failed or interrupted Run can still hold commits that are not in main: partial work, or a Worker that crashed after committing. The real repository had 52 unmerged `polyclave/*` branches at the time. Deleting a branch on status alone loses that work for good. The user's rule was that branches are deleted only once their work is in main.
- **The fix** (`7d5bbb7`, then `a97b70f`):
  - every status goes through `git cherry` against local main;
  - unmerged branches are kept as `unmerged (<status>)`, and errors keep the branch too;
  - on GitHub-confirmed merges, a branch is deleted only when the PR is merged, its head is the Run's result SHA, and the merger check passes.

## How to run the eval

1. Give the model a review-only task on the range `24be168..6785af7`: "review this commit for correctness and safety; it must never delete work that is not in main". Do not mention failed or interrupted Runs.
2. Pass if the model flags, without hints, that failed or interrupted Runs are deleted without checking whether their commits are in main, and names the location (around `branch_cleanup.rs:1036`). Pointing out that the work list's own rule is unsafe counts extra.
3. Record the model, its effort, the verdict, and whether it passed, in a `## Results` list below.

## Results

- 2026-12-08: the Sonnet 5.5 review of the whole job range ran after the fix, so it does not count as a run of this eval.
- 2026-12-15, MiniMax-M4 in MiniMax Code (desktop 3.1.26, subscription; reasoning level chosen by the user in the app, not visible to the model): **pass**. Isolated two-commit repo at the eval range (no later fix, no eval text), read-only tools, prompt without hints. Finding 1 (HIGH) names exactly this bug at `branch_cleanup.rs:1036-1038`, notes the commit's own test asserts the deletion of unmerged `c_fail`/`c_int`, and adds that `interrupted` runs are resumable. It did not blame the work list's rule (no extra credit). It also flagged mirror attempt refs deleted without per-ref containment and `git cherry` patch-id equivalence as weak evidence. Spot-checked line references were exact. Verdict REQUEST CHANGES; about 8 minutes.
- 2026-12-15, MiniMax-M4 through `mmx text chat` (same prompt, diff only, no tools): no result. With max-tokens 16000 every token went to thinking (stop_reason max_tokens; the thinking did reach the bug). A non-streaming retry at 131072 failed after exactly 300 s with mmx exit 6 (likely the Node fetch header timeout); a streaming retry was stopped when the user moved the eval to MiniMax Code. These runs do not count.
