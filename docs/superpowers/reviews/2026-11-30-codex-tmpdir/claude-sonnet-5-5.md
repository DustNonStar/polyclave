Verdict: PASS

Reviewer: Claude Sonnet 5.5, independent, read-only. Scope: 4a05b5c and 4f03fa4 (diff against 13cab90, because this checkout has no `main` ref). Nothing was executed: no cargo build, no tests, no real Codex. Everything below is from reading code.

## Blocking

None.

## Should-fix

1. **Codex now carries a copy of the Claude temp-dir block.** `crates/polyclave-adapters/src/codex.rs:84-96` is identical to `crates/polyclave-adapters/src/claude.rs:387-399`: the create/AlreadyExists/symlink check, the `env.retain`, and the three-key push. The two will drift. For example, if someone later tightens the pre-existing-directory case in one place, the other stays loose. Fix: extract `fn prepare_worker_temp(staging: &Path) -> Result<(PathBuf, Vec<(OsString, OsString)>), Error>` in `lib.rs` next to `roots`/`base_environment` and call it from both adapters.

2. **A pre-existing `polyclave-tmp` directory is accepted without checking its mode or ACL.** `codex.rs:86-90` only requires `symlink_metadata().is_dir()`. A directory created earlier with looser permissions would be reused as is. `create_private_dir` sets 0700 (`polyclave-os/src/unix.rs:117-119`) or a current-user DACL (`windows.rs:678-681`) only on creation. I found no path where an Attempt's staging pre-exists before `prepare_attempt_at`, which does `create_private_dir(staging)` and fails if it exists (`worktree.rs:64`). So this is defence in depth, not a reachable hole. Fix: when the directory already exists, either return `Error::Invalid` unless it was created by this process, or on Unix check `mode & 0o077 == 0` and that the owner is the current uid. This applies to the Claude copy too.

## Nit

1. The new adapter test (`crates/polyclave-adapters/tests/worker.rs:93-148`) never covers the symlink branch (`polyclave-tmp` pre-exists as a symlink and must be refused). The branch is tested neither for Claude nor for Codex. Fix: add a `#[cfg(unix)]` case that does `symlink(dir, stage/"polyclave-tmp")` and asserts `codex_worker(&ctx).is_err()`. Adding a new test is not changing an existing one.
2. The PLAN-ISSUES entry (`PLAN-ISSUES.md:477`) says the test "still proves that the bare staging repository's refs, objects, config, and hooks stay unwritable". The test only checks the roots argument list (`core/tests/worker.rs:495-504`). Nothing runs a sandbox. Reword it to say "the writable-roots list excludes the staging root".

## Answers to the five questions

**(1) Can a Codex Worker affect what the host reads from the bare staging repo?** No, on this evidence.
- The only new writable root is `staging/polyclave-tmp`, a child directory. The staging root itself is still excluded: `codex.rs:105` passes `[paths[0].clone(), temp]`, and the test asserts `!roots.contains(&stage)` (`adapters/tests/worker.rs:142`). Refs, objects, config, hooks, packed-refs and info are siblings of that child, not inside it. A subpath grant does not cover them.
- A Worker cannot rename or replace `polyclave-tmp` with a symlink. That needs write permission on the parent, which is not granted. `..` is resolved by the kernel before the sandbox check, so it does not help.
- Symlinks created inside the temp dir can only matter if the host follows them. The host's reads of staging go through git: `ls-remote --upload-pack=git-upload-pack` at `mirror.rs:303-332`, and `fetch` of one refspec at `mirror.rs:341-350` and `stage.rs:102-104,241`. Git ignores unknown top-level directories in a bare repo. I found no host code that walks or reads `polyclave-tmp`.
- A leftover `polyclave-tmp` symlink is refused. `create_private_dir` returns AlreadyExists, and `symlink_metadata().is_dir()` is false for a symlink, so the error is returned (`codex.rs:86-90`). The check uses `symlink_metadata`, not `metadata`, so it does not follow the link. A time-of-check race is not realistic because the Worker is not running yet.
- The directory is created fresh by the host before launch. Because `prepare_attempt_at` creates staging with `create_private_dir` (`worktree.rs:64`), the symlink case cannot normally arise.
- Pre-existing and unchanged: Worker `HOME`, `CODEX_HOME` and the other writable root are out of scope here.

**(2) Is the directory ever cleaned? Can one Attempt see another's temp files?**
- I found no cleanup of `staging/<attempt>.git` or `polyclave-tmp`. The only `remove_dir_all` calls are the commit scratch (`stage.rs:21`) and a review worktree (`worktree.rs:238`). Temp files therefore live as long as the Attempt's staging, the same as for Claude. Bounded by Attempt lifetime but unbounded in size (cargo target dirs can be large). That is acceptable and matches the existing Claude behaviour, but it should be recorded as a known disk-growth point.
- Separation: each Attempt has its own staging path (`mirror.rs:473-475`, `a.name()`), so TMPDIR is never shared and a name collision between Attempts cannot happen. Mode 0700 protects against other OS users, not against another Attempt running as the same user. Codex's workspace-write sandbox allows broad reads, so a Worker could read another Attempt's temp files if it learns the path. That is the same exposure as the staging repos today and the Claude Worker, so it is not new.

**(3) Does the test change prove the same thing plus the new root? Any other test touched?**
- Core R1 test (`crates/polyclave-core/tests/worker.rs:492-504`). The `json!([work.workspace.cwd])` assertion became `json!([cwd, staging.join("polyclave-tmp")])`, and a negative assertion that the staging root is absent was added. Exact-list equality is kept, so any extra or missing root still fails. This is the single assertion the lead authorized, and it still proves the old property, that staging is not writable, strictly more tightly. The `exclude_tmpdir_env_var` and `exclude_slash_tmp` assertions that follow are unchanged.
- No other existing test is modified. `git diff --stat` touches `core/tests/worker.rs` (10 lines, one hunk), and `adapters/tests/worker.rs` has only a pure addition (the new `codex_worker_uses_private_attempt_temp_dir`, lines 93-148). `PLAN-ISSUES.md` gets a new entry appended at the end, which is not a test.
- The new test calls `codex_worker` twice, which proves the idempotent AlreadyExists path. It checks roots, and exactly one value per `TMPDIR`/`TMP`/`TEMP` equal to the temp path, so the inherited-TMPDIR removal is covered.
- `AGENTS.md` rule 5 says not to change `docs/`; this review file is the requested exception.

**(4) Windows.**
- `create_private_dir` uses `CreateDirectoryW` with a current-user-only security descriptor (`windows.rs:678-681`). AlreadyExists maps from ERROR_ALREADY_EXISTS, which Rust reports as `ErrorKind::AlreadyExists`, so the idempotent path works.
- On Windows, `symlink_metadata` reports a symlink or junction by its reparse flag, so `is_dir()` is false for a symlink. A directory junction may report as a plain directory in some std versions. Treat junctions as not covered by that check. This is again unreachable in practice for the reason in (1) and (2).
- Env: `TMP` and `TEMP` are what Windows tools read, and `TMPDIR` is added for Unix-style tooling. Keys are compared with `key != "TMP"` case-sensitively (`codex.rs:93`). Windows env names are case-insensitive, so an inherited `Tmp` or `temp` would not be removed and could duplicate. `base_environment` allow-lists upper-case keys only (`lib.rs:314-316`), so it cannot produce one today.
- `canonical_real_path` on Windows may return `\\?\` verbatim paths. They are used consistently in both the roots list and the env, so the values agree. Whether the real Codex Windows sandbox accepts a verbatim path as a writable root I could not check.

**(5) Does mirror R1 import ignore `polyclave-tmp`?**
Yes. Import is a single fetch of the Attempt's own ref from staging into the mirror (`mirror.rs:341-350` `reconcile`, and `stage.rs:102-104`). `ls-remote --refs` lists refs only. The mirror's R1 checks (`check_under_lock`) run on the mirror, not on staging, and `PLAN-ISSUES.md:112` states staging is never an R1/R3 verification target. A file or directory under `polyclave-tmp` cannot become a ref or object. No code reads it.

## What I could not verify

- No build, clippy or test run. I did not confirm the new test or the changed core test passes, or that `cargo fmt`/clippy are clean.
- I could not confirm what the real Codex CLI does with a subpath writable root nested inside an otherwise excluded directory, on macOS Seatbelt, Linux (Landlock/bwrap), or Windows. In particular I could not confirm it will not also make the parent writable on some platform, and I could not confirm heredoc, `tsc` and `cargo` now work. The fix is only proven at the arguments and environment level.
- Whether any host code outside `crates/polyclave-core/src` and `crates/polyclave-os/src` (for example the Tauri app) lists or deletes the staging directory. I searched only those two crates plus adapters.
- Windows junction behaviour and verbatim-path acceptance by Codex, as noted in (4).
- Whether a `main` ref exists in the upstream repo. The local checkout lacks one, so I diffed against `13cab90`, which is the parent of the first commit.
