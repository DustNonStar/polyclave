# Polyclave v5 — hub-local-git: the read tools work on local git, GitHub is optional

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** user decisions 2026-12-07 — Dot never works on GitHub or in the cloud again, branches are created locally, and a project may never be pushed to GitHub. The four read tools added by `hub-readonly-tools` go to GitHub first; they must read **local git first**, with GitHub only as a fallback.

## Global Constraints

- One commit. No new dependency.
- **Read-only, no network for the local path:** `git for-each-ref`, `git log base..branch`, `git diff --stat`, `git show <ref>:<path>`. Never fetch, never write a ref, never touch the working tree or the index (`--no-optional-locks`, and no command that needs them).
- Same caps as the GitHub path: 256 KiB of UTF-8 text, binary refused, bounded lists that say when they truncated.
- Every answer carries `source: local | mirror | github`, and for a local ref the ref's commit time.
- **Acceptance through the real path:** a scratch repository with **no remote at all**, driven through the real Hub MCP path with a fake non-dsh CLI (the pattern of `fa08c65`), with no GitHub server running.

## Task 1: local first, GitHub as fallback

- [ ] **Step 1: where to look, in order.**
  1. **Local git in the project's `repo_cwd`** — `refs/heads/*` including `dot/*` and the `polyclave/<runId>` branches each done Run is fetched back into (spec decision 26), plus `refs/remotes/*`.
  2. **Polyclave's own mirror** for the Run refs (`agent/<runId>/a<n>`, `refs/bases/<runId>`), which is where a Worker's commits land before they reach a branch.
  3. **GitHub**, only when the branch is not found locally **and** the project has a GitHub remote with the SCM client configured.
- [ ] **Step 2: failing tests first**, in a scratch repository with no remote: `list_branches`, `branch_commits`, `read_branch_file` answer from local git, each labelled `source: local` with the commit time, with no network available at all.
- [ ] **Step 3:** implement over the local git path, keeping the existing GitHub calls as the fallback and the same caps; a branch present only on a fake GitHub server is answered by it and labelled `source: github`.
- [ ] **Step 4: `branch_ci_runs` when the project has no GitHub** returns a clear "no CI for this project; see the host verification of the Run"; when the branch names a `polyclave/<runId>`, include that Run's host check result. A missing CI is not an error.
- [ ] **Step 5 (authorized test changes, lesson 44).** Two tests on the merged `hub-readonly-tools` branch assume GitHub answers first and change with this Task:
  - `bins/polyclaved/src/hub_api/tests.rs::non_dsh_hub_turn_reads_branch_commits_file_and_ci` — the scratch repo has a local `dot/test`, so `list_branches`, `branch_commits` and `read_branch_file` must now come from local git with `source: local`; `branch_ci_runs` still comes from the fake GitHub server (CI is a GitHub concept) and keeps its assertions. Add a case where the same tools answer with no GitHub server running at all.
  - `bins/polyclaved/src/hub_api/tests.rs::readonly_branch_tools_use_project_origin_and_scm_client` — same split: local answers for branches, commits and files; GitHub for CI.
  Both changes are authorized here. Keep every other assertion in them.
- [ ] **Step 6:** commit `feat(hub): read branches and files from local git, github as fallback`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- The real-path acceptance above, plus one hand check on a real project with no remote: the four tools answer for a `dot/` branch and for a `polyclave/<runId>` branch.
