# Review: p0 batch 3 Part 1a (`feat(hub): plan pr review ranges in chunks`)

**Verdict: approve with nits**

Reviewed `git diff HEAD^ HEAD`. I could not run cargo; the findings below come from reading the code.

## Scope and Do items

Part 1a owns Task 1 Do items 1–4 and 9. Each is implemented as written.

- **Item 1, `review_plan`:**
  - `crates/polyclave-hub/src/pr_gate.rs:51` has the full-OID checks and the `clean_git` flags.
  - It builds `commits`, `stat`, `files` from `-z --name-status --no-renames`, and `chunks` (`pr_gate.rs:43-49`, `:67-175`).
  - `ReviewDiff` and `review_diff` are removed.
- **Item 2, exclusions:**
  - `pr_gate.rs:113-137` excludes the five lockfile names (reason `lockfile`), any `generated` path segment (`generated`) and numstat `-\t-` files (`binary`).
  - Excluded files are listed in `files` but get no chunk text.
  - `host_high_risk_reason` is untouched.
- **Item 3, chunking:**
  - `REVIEW_CHUNK_BYTES` is 48_000 and `MAX_REVIEW_CHUNKS` is 24.
  - `split_review_patch` (`pr_gate.rs:178`) splits at `@@` hunks, then at lines, then at UTF-8 char boundaries.
  - Parts are labelled `<path> (part k/n)` (`:145-151`) and each label is pushed into the chunk's `files`.
  - `too_large` is set when there are more than 24 chunks.
  - `reviewable_diff` (`:878`) escalates `diff_too_large` with the chunk count.
  - `MAX_REVIEW_DIFF_BYTES` is removed.
- **Item 4, Off mode:** the pre-push check at `pr_gate.rs:1318-1331` runs only when `review_mode != Some(Off)`. The second `reviewable_diff` call (`:1622`, revise path) is correctly left alone, because a revise loop implies a reviewed mode.
- **Item 9:** `diff_capped` is unchanged.
- **Interim reviewer text:**
  - `bins/polyclaved/src/hub_api.rs:425-465` joins the plan's chunks, with the commit list, stat and exclusions, into one prompt.
  - `plan.too_large` returns `Error::Limit`.
  - This matches the Part 1a split-dispatch wording.
- **Nothing from Part 1b or Part 2 was built.**
  - I found no `chunk_*` request fields, no coverage receipt, no `coverage_json` column and no `Error::ReviewCoverage`.
  - There is no schema change, no `user_version` bump and no new dependency.
  - `is_none_or` is already used elsewhere in the repo.

## Test changes

The three existing tests and `RangeReviewer` changed only as the plan authorizes.

- **`reviewer_sees_the_whole_two_commit_pr_range`:**
  - The commit count and SHA assertions now read `plan.commits`.
  - The patch assertions read `plan.chunks[0].text`.
  - Each assertion keeps its meaning.
- **The two oversized-range tests:** only the fixture size and the `ReviewPlan { too_large: true, .. }` match changed. The escalation and no-push/no-PR assertions are unchanged. I did not see the full bodies of these two tests, only the changed hunks.
- **`RangeReviewer`:** `ReviewDiff` became `ReviewPlan`, as the standing authorization allows.
- **Listing:** `PLAN-ISSUES.md` lists all three tests with `file:line` and the old and new expectation.

## New tests

The new tests prove the behaviour, with the gaps listed under N2.

- `review_plan_chunks_files_and_excludes_generated_lock_and_binary` checks two 30 KB files give two chunks that cover both files. It also checks lockfile, `generated/` and binary files are excluded with their reasons and that their secret content is in no chunk text.
- `review_plan_splits_long_utf8_line_without_losing_bytes` checks:
  - at least three labelled parts of at most 48,000 bytes;
  - the multi-byte run survives joined;
  - `split_review_patch(...).concat()` equals the input.
- `review_off_pushes_even_when_range_exceeds_chunk_limit` confirms the plan is `too_large`, then checks the push and the PR happen and no review is submitted.
- Over-limit escalation is covered by the two authorized tests.

## Findings

### N1 (nit): lossy decoding of git output can silently drop a file's patch
- **Where:** `pr_gate.rs:67` (`from_utf8_lossy` in `run`) and `:97-106` (the per-file `:(literal)` diff).
- **Problem:** a path that is not valid UTF-8 becomes `U+FFFD`. The per-file literal pathspec then matches nothing and returns an empty patch.
- **Effect:** the file appears in `files` and in a chunk's `files`, but the reviewer sees no patch for it. Part 1b's union check cannot catch this, because the path is present.
- **Suggested fix:** treat a non-UTF-8 path, or an empty patch for a non-excluded status, as `Error::Policy` or as an exclusion with a reason.
- This is rare, and the old code was also lossy on content.

### N2 (nit): test coverage gaps against the plan list
- The plan asks for "a single 120 KB file splits into labelled parts that are all covered". The multi-line, hunk-boundary path through `split_review_patch` has no dedicated test; only the single-line case does.
- The exclusion test doesn't assert that chunk `files` has no excluded path. The text check is indirect.

### N3 (nit): a file or directory named `generated`
- `path.split('/').any(|p| p == "generated")` includes the last segment. A regular file named `generated` is therefore excluded too. The plan says "directory segment".
- Skipping the final segment would fix it.

### N4 (nit): unbounded work before the `too_large` verdict
- `review_plan` runs one `git diff` per file and builds every chunk before it decides `too_large`. A huge range of thousands of files or very large patches costs memory and time, and the plan is discarded anyway.
- Stopping early once `chunks.len() > MAX_REVIEW_CHUNKS` would bound this.
- This is not a correctness issue.

### N5 (nit): interim prompt size
- Until Part 1b, a range of up to 24 chunks (about 1.1 MB) goes to the reviewer in one prompt. The plan accepts this.
- The `hub_api.rs:426-428` comment about "refuses one too rather than..." is slightly stale now. This is cosmetic.

## Leaks

I found no secret or raw GitHub body added. Excluded file content is never read into the plan beyond the numstat markers.
