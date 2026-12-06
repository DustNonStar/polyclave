# Polyclave v5 — worker sandbox: keep every permission work needs, tighten only what it does not

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** spec decision 19 extended, user decision of 2026-12-05: the Worker sandbox stays, every permission an agent needs to work stays, and only what work does not need is tightened. Windows process isolation is out of scope ("later").

**Where it stands** (checked with `sandbox-exec` against the same rules `MacosSeatbeltIsolation::profile_for_vendor` renders): writes outside the roots are refused; `launchctl submit` and LaunchServices `open` of a planted `.app` are refused; a Worker's environment is the `base_environment` allowlist; host git runs with an empty `hooksPath` and no system or global config; the PR gate re-reads touched paths from the mirror. A Worker cannot bind or accept on loopback unless it is `agy`, cannot reach `tcp :80`, and `ps` is refused.

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- Never widen a rule beyond what the Task names; every widened rule gets a test that shows what it still refuses.
- Timing in tests from events, never sleeps.
- **Acceptance through the real path (user rule 2):** each Task's test renders the real profile and runs a real sandboxed child under it — `sandbox-exec -p <rendered profile>` — and asserts both what now works and what is still refused. A test that only inspects the profile text does not count.
- The worker writes to a vendor home and to `<staging>/polyclave-tmp`; the Hub and the one-shot reviewer run outside Seatbelt and must never share a writable home with a Worker.

## Impact scan (lesson 44, before Task 1)

- `crates/polyclave-adapters/src/claude.rs`: `profile_for_vendor` and the `agy_loopback` / `pty` fragments; the profile tests beside it are authorized to gain the new rules.
- `crates/polyclave-adapters/src/acp.rs`, `cli_provider.rs`: how each vendor's home and `add_dirs` are chosen.
- `bins/polyclaved/src/hub_api.rs` (`:2541` today): where the Hub's and the one-shot reviewer's homes are created — that is the path that must stop sharing a Worker-writable directory.
- `tests/`: if a shared fake vendor CLI is needed for the real-path tests, add it under `tests/fixtures/` and name it here.
- If a test outside this list contradicts a Task: finish the Task, run the whole suite, and report every conflict in **one** `PLAN-ISSUES.md` entry.

## Task 1: loopback and port 80 for every vendor

- [ ] **Step 1: failing test.** Render the profile for `claude` and for `dsh`, run a sandboxed child that binds `127.0.0.1:0` and accepts one connection: refused today, allowed after. The same child binding `0.0.0.0` must stay refused for every vendor. For the outbound rule the assertion is the opposite way round — a connection to a non-loopback address on `:80` is *refused today and allowed after* (that is what the rule adds: plain HTTP to the internet), while an outbound connection to a non-loopback address on a port that is neither `:80` nor `:443` stays refused, and so does any outbound connection to a loopback address by IP.
- [ ] **Step 2:** give every vendor the loopback rules `agy` has (network-bind and network-inbound on `localhost:*`, outbound to `localhost:*`), and allow outbound `tcp :80` with the same localhost-by-IP exclusion `:443` already has. Keep the daemon's bearer requirement: a Worker still cannot read the token.
- [ ] **Step 3 (authorized by name, lesson 44):** `crates/polyclave-adapters/tests/worker.rs::claude_worker_seatbelt_isolates_host_state_and_allows_only_its_mcp_port` asserts `!connect(&main_api)` — a Worker cannot reach the daemon's loopback port. This Task widens loopback to every vendor on purpose, so that assertion changes: rename the test to say what still holds (`…_and_cannot_read_the_token`), assert the connection is now allowed, that an unauthenticated request to it answers `401`, and that the token file stays unreadable. Every other assertion in it stays.
- [ ] **Step 4 (security fix from the early check):** the blanket `(remote tcp "localhost:*")` for every vendor lets a Worker reach every loopback service on the machine — postgres, the vendors' language servers, and an unsandboxed app's inspector socket, which is a sandbox escape. Replace it:
  - outbound loopback is **the MCP port plus a reserved per-Run dev port range** (20 ports, one literal rule per port), not `localhost:*`; agy keeps whatever its language server needs, pinned into that range or recorded in `PLAN-ISSUES.md` if the CLI cannot be told;
  - the Worker's environment names the range (`POLYCLAVE_DEV_PORTS=<start>-<end>`, `PORT=<start>`) so a dev server or a browser test has somewhere to listen;
  - a per-Run offset derived from the Run id keeps two parallel Runs from choosing the same slot;
  - **real-path test:** under the shipped profile, connecting to a loopback listener *outside* the range is `EPERM`, a listener *inside* the range works, and the MCP port works.
- [ ] **Step 5:** commit `feat(adapters): loopback and plain http for every vendor's worker`.

## Task 2: separate homes, and a write scope no wider than work needs

- [ ] **Step 1: failing test.** A Worker's writable home and the Hub's home are different directories after a Run and after a Hub turn; a Worker cannot write the Hub's home (a sandboxed write is refused), and both still log in — a login file present in the Worker's home is read by the Worker and one in the Hub's home is read by the Hub.
- [ ] **Step 2:** split `isolated-homes/<vendor>` into a Worker-writable home and a Hub/one-shot home a Worker cannot write; link or copy the login into both as today; keep sessions, memory and skills working in each.
- [ ] **Step 3: failing test.** An `agy` and a `dsh` Worker may write `<staging>/polyclave-tmp` and are refused elsewhere in the staging repository; `claude` keeps today's rule.
- [ ] **Step 4:** narrow `agy`/`dsh` write scope to `<staging>/polyclave-tmp` (they pass staging in `add_dirs` today); commits still go through the host tool, so no capability is lost.
- [ ] **Step 5:** commit `feat(adapters,daemon): give workers their own home and a narrow write scope`.

## Task 3: a vendor reads only its own credential

- [ ] **Step 1: failing test.** A sandboxed child of a `claude` Worker reads `~/.claude/…` and is refused `~/.dsh/.credentials.yaml`, `~/.gemini/…`, the Codex login, shell histories, browser profiles, `~/Library/Cookies`, Mail and Messages; and a package-manager config (`~/.npmrc`, `~/.cargo/config.toml`, `pip.conf`) stays readable, because installs need it.
- [ ] **Step 2:** add those denials per vendor, derived from the vendor so one table drives all four profiles.
- [ ] **Step 3: say what cannot be fixed here.** A same-user process's environment is readable through `sysctl KERN_PROCARGS2` and Seatbelt cannot block it (seven variants tried). Record in `PLAN-ISSUES.md` that the daemon must be started with a clean environment and that the Codex Hub MCP token must move to a private file — a separate job, not this one.
- [ ] **Step 4:** commit `feat(adapters): each vendor reads only its own credential`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- One live Worker run per vendor (login, edit, `cargo test` in the worktree) and one Hub turn, on a scratch daemon; the report says which of the four ran.
- Hand check in the desktop window at 1440 and 375 for anything the UI shows about a Worker's home.
