# Batch 8-9 Audit - slice-5b-os-adapters

- Code Baseline SHA: `b33f4cd`
- Dispatch Baseline SHA: `ac80b89` (verified: `git diff --stat b33f4cd..HEAD -- ':!docs'` is empty, so code is identical to the baseline)
- Vendor / Observed Model / Effort: `unknown (host preflight)` for all three
- Network Access Observed: `no (unused)`

## Executive Summary

- Three P1 defects, none inside the six non-cuttable invariants but all inside live paths. (1) Windows `write_private_file` holds an exclusive share-mode-zero handle across create, write and fsync, which is the mechanism-level root cause of the documented Windows os error 32 flake, with two named racers. (2) Unix cancellation has no bound: `Process::cancel` is a no-op and the runner then calls an unbounded child wait, so a refused process-group signal parks a turn thread at 0 CPU forever, which is exactly the shape of the reported released-worker hang. (3) The advertised 128 KiB `submit_result` report cap is unreachable behind the 64 KiB body cap, and that same cap rejected several longer drafts of this report during this session.
- The sandbox and credential core is sound and test-pinned: default-deny Seatbelt with later narrower denies, fail-closed refusal off macOS, an allowlisted base environment proven by the fixture, and loopback confinement asserted against real sandbox-exec.
- Four over-grants remain, all tightening-only: any-port loopback bind and inbound, proxy rules that validate a host then discard it, unconditional claude/agy/dsh egress with no per-Run switch, and a per-UID temp directory shared across concurrent Claude Runs.
- D2 yield: two cut candidates with zero blast radius, since `desktop_idle_secs` has no production consumer and `acp::translate_update` is dead while the bridge duplicates it inline, plus four test-only public wrappers and unreachable `parse_agy` print-mode branches, about 200 LOC in total.
- Windows cannot run three of four vendors, by design and fail-closed, but Batch 9 planning must account for it.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | novel | `crates/polyclave-os/src/windows.rs:1249` | Private-file create is exclusive, so a concurrent opener gets os error 32 |
| F2 | P1 | static-inference | novel | `crates/polyclave-os/src/unix.rs:225-228`, `runner.rs:742` | Cancel ends in an unbounded child wait and can park a turn thread at 0 CPU |
| F3 | P1 | static-inference | novel | `crates/polyclave-adapters/src/mcp.rs:807` versus `:222` | 128 KiB report cap unreachable behind the 64 KiB body cap |
| F4 | P2 | static-inference | novel | `crates/polyclave-os/src/windows.rs:947-952` | Windows `scope_subtree` ignores root and marker, picking an arbitrary job |
| F5 | P2 | static-inference | novel | `crates/polyclave-os/src/windows.rs:511-519` | `CommandTree::drop` aborts the process on any drain error |
| F6 | P2 | test-evidenced | novel | `crates/polyclave-adapters/src/claude.rs:596-601` | Worker may bind and accept inbound on any loopback port |
| F7 | P2 | static-inference | novel | `crates/polyclave-adapters/src/claude.rs:225-247` | Proxy rules pin the port but discard the validated host |
| F8 | P2 | static-inference | novel | `crates/polyclave-adapters/src/claude.rs:429` | No per-Run egress switch for claude, agy or dsh |
| F9 | Cut | static-inference | novel | `unix.rs:1261-1301`, `acp.rs:169-176`, `lib.rs:148-153` | Dead production code plus test-only public wrappers |
| F10 | Cut | static-inference | novel | `crates/polyclave-adapters/src/agy.rs:95-181` | `parse_agy` print-mode branches unreachable behind the ACP bridge |
| F11 | P2 | static-inference | novel | `crates/polyclave-adapters/src/lib.rs:448` | Create-new idempotency hand-rolled four times and missing once |
| F12 | P2 | test-evidenced | novel | `crates/polyclave-adapters/src/acp.rs:796-1037` | 240-line phrase-thesaurus classifier for one vendor message |
| F13 | P2 | test-evidenced | novel | `crates/polyclave-adapters/src/claude.rs:717-728` | Per-UID temp directory shared by every concurrent Claude Run |

## Prioritized Action List

- Must fix before Batch 9 (P0/P1): F1, F2, F3.
- Fold into Batch 9 design: F4, F5, F6, F7, F13 (all narrowing), F8 (a per-Run network-none switch), F11.
- Cut or simplify: F9 first, since it is free, then F10; F12 deferred to the provider refactor with its negative cases kept as the pinning test.
- Defer: F5's abort policy, the F12 rewrite, and Windows vendor coverage, which is a product decision.

## Callers

- Coverage Declaration. Full read, production only: all four files of `crates/polyclave-os/src` (3,225 production lines), all seven files of `crates/polyclave-adapters/src` (5,033 production lines), and `tests/fixtures/fake_agent.rs` (241). Grep-only: the inline test modules of those files (2,031 lines), `crates/polyclave-os/tests` (323), and `crates/polyclave-adapters/tests` (6,791, read as test names plus the network assertions at `worker.rs:2358-2500` and the classifier pin at `acp_bridge.rs:1484-1533`). Targeted cross-file reads for anchor verification only, not audited here: `runner.rs:300-419` and `630-809`, `cli_provider.rs:810-1060`, `daemon.rs:30-215`, `main.rs:210-320`, `recovery.rs:1-60`. Not touched: everything else, which belongs to other slices.
- Inspected surfaces: supervision (`spawn_supervised` through `platform::spawn` and `supervisor_exec_entry`, teardown through `Supervised`, `ManagedChild`, `CommandTree`, `kill_scope`, `kill_process_tree`, `exclude_old_supervisor`); turn scope (marker writers, `scope_children`, `scope_subtree`, `kill_scope`, `is_turn_mcp_server`); sandbox (`WorkerIsolation`, `MacosSeatbeltIsolation`, `render_seatbelt_profile`, the `roots` overlap guard); credentials (`prepare_isolated_home`, `prepare_hub_home`, `base_environment`, `claude_auth_environment`, keychain read and write); Worker MCP (`auth`, `dispatch`, `call`, `handle`, `active`, `definitions`, `safe_text`); ACP permissions (`permission_answer_for_worktree`, `is_host_mcp_tool_call`, `is_outside_worktree_edit`).

## Safety constraints

- Non-Cuttable Invariants Audit. None of the six is violated, and four findings are tightening opportunities that must not be resolved by loosening.
  1. R1/R3 and Attempt isolation hold: `active()` (`mcp.rs:520-546`) requires running status, authorized phase, an unrevoked token, the current attempt (`a.attempt_no = r.current_attempt`, not superseded or cancelled) and a non-terminal Run. `submit_result` re-checks the token after every host call (`mcp.rs:181,256-277,296,354`), writes the receipt in one transaction that re-validates the turn (`295-333`), and gates non-review receipts on `verified_tip` (`266-277`). Review-only is enforced twice (`224-236` plus tool omission). No path to a wrong done was found.
  2. Git red lines are not in this slice: `commit_and_stage` delegates to `HostTools` (`mcp.rs:38-51,168-196`).
  3. Sandbox fail-closed and credential isolation are intact: off macOS claude, agy and dsh refuse to start (`claude.rs:748-758`, `agy.rs:23`, `dsh.rs:171`, pinned by `worker.rs:244,1741`), and the Worker profile is default-deny (`claude.rs:495-544`).
  4. The Worker MCP token surface is per-turn, host-scoped, at most 256 bytes, Origin-rejecting (`mcp.rs:795-797`), body-capped and fail-closed. The bridge strips the token from its child environment (`acp.rs:1308`) and dsh keeps it only in the overlay header (`dsh.rs:96-107`). No bypass found.
  5. Untrusted data stays data: vendor stdout is parsed only, consult output is capped and redacted (`mcp.rs:387-395`), and memory proposals remain candidates while brief and search read verified items (`396-441,460-465`).
  6. Private permissions: Unix 0700 and 0600 (`unix.rs:447-464`), Windows current-user DACL (`windows.rs:1184-1235,1243-1259`). F1's fix must keep the DACL, because share mode is not a permission mechanism.
- Verification of the plan's to-verify claims.
  - Windows os error 32 (`daemon.rs:114`, `cli_daemon_lifecycle.rs:151`): confirmed mechanism, reproduction unverified. The racers are `main.rs:315-321` after `main.rs:304` and `daemon.rs:137-139` after `daemon.rs:119`, and only the exists error is tolerated.
  - `worker.rs:838` Windows 10060: partial, since a bounded retry already exists (`worker.rs:836-870`, mirrored in `fake_agent.rs:199-223`); sufficiency needs host verification.
  - The released-worker zero-CPU hang: confirmed as a code-level unbounded wait (F2), with the trigger needing host verification.
  - Windows verbatim path prefix in `canonical_real_path`: refuted, no defect, since dunce strips it (`path.rs:5-7`), `normalize_link_target` covers both forms (`lib.rs:740-753`), migration is case-insensitive (`lib.rs:506-537`), and `supervision.rs:67` pins path stability.
  - `sandbox-exec` as a single point of failure: confirmed, one backend (`claude.rs:129-133`); losing it means zero Worker capability on macOS while staying fail-closed.
  - The agy sandbox flag: refuted as stale, since it is passed only for non-Worker policies with a stated reason (`acp.rs:1294-1300`); the dsh overlay and codex service tier are live (`dsh.rs:74-110`, `codex.rs:77-82`).
  - `can_stage` gating is correct (`mcp.rs:531-538`, enforced again at `131-138`); the body cap versus the report cap is confirmed inconsistent (F3); the test-status vocabulary is passed, failed or pending only (`dto.rs:424-431`) and needs a matching note (`mcp.rs:656-676`), no finding.

## Frequency claims

- Module Complexity Budget. Production lines; the public-fn count includes crate-public; switches are distinct production environment reads.

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---:|---:|---|---:|---|---|
| `os/src/lib.rs` | 574 | 30 | 0 (io::Error) | 0 | 9 inline | macOS, real processes |
| `os/src/path.rs` | 52 | 4 | 0 | 3 | 1 inline | macOS |
| `os/src/unix.rs` | 1,302 | 30 | 0 | 0 (2 test-only) | 18 inline | macOS; Linux procfs via CI |
| `os/src/windows.rs` | 1,297 | 30 | 0 | 2 | 10 inline, 6 standalone | Windows CI only, intermittent |
| `adapters/src/lib.rs` | 1,048 | 23 | 3 | 34 | 48 standalone | macOS, real CLIs |
| `adapters/src/claude.rs` | 927 | 13 | shared | 6 | in `tests/worker.rs` | macOS, real sandbox-exec |
| `adapters/src/acp.rs` | 1,582 | 17 | BridgeError 3, RpcCode 3 | 4 | 24 standalone | macOS; payloads cited as agy 1.5.26 |
| `adapters/src/agy.rs` | 182 | 2 | none | 3 | shared | macOS |
| `adapters/src/dsh.rs` | 322 | 13 | none | 2 | shared | macOS |
| `adapters/src/codex.rs` | 146 | 4 | none | 5 | 1 inline | macOS |
| `adapters/src/mcp.rs` | 826 | 4 | CallError 4 | 0 | 11 standalone plus inline | yes |
| `tests/fixtures/fake_agent.rs` | 241 | 0 | none | 8 fixture switches | n/a | CI |

- Trigger and intervention evidence. Teardown is defended twice, by process group or Job Object and by the turn-scope environment sweep (`unix.rs:1122-1159`), pinned by three tests: a setsid grandchild is killed, a normal exit leaves no background group members, and a released descendant is excluded from the host kill. The sweep excludes the turn's own MCP children by executable and argv on Unix but by image name only on Windows (`windows.rs:1060-1065`), so a node or python MCP server counts as turn work forever there, which affects liveness only and never teardown. The Hub liveness probe runs only after the quiet budget (600 s default) and then once per interval (`cli_provider.rs:1013-1040`), so its process scan is not steady-state load. Cancellation contributes one unbounded wait per cancelled turn (F2), the only control-plane action here that can block indefinitely.

## Findings

### F1 [P1] [static-inference] [novel] Windows private-file create holds the file exclusively, so a concurrent opener gets os error 32
- Location: `crates/polyclave-os/src/windows.rs:1243-1259` (share mode at `1249`); racers `bins/polyclaved/src/main.rs:304` then `315-321`, and `bins/polyclaved/src/daemon.rs:119` then `137-139`.
- Problem: the create asks for write access with a share mode of zero, so the handle is exclusive across create, write and fsync, and any second open, whether read, write or delete, fails with ERROR_SHARING_VIOLATION (32). `lock_host` creates `host.lock` and then opens it read plus write; `start_on_demand` creates `daemon.log` and then opens it for append; both tolerate only the exists error. Two mcp-lead processes racing `start_on_demand` therefore collide exactly where the fact pack records os error 32 for `concurrent_mcp_leads_share_one_daemon`, and `cli_daemon_lifecycle.rs:151` surfaces it because the losing CLI prints no JSON.
- Action and Blast Radius: allow read, write and delete sharing at `1249`. Do not weaken the DACL at `1234`, which is the actual permission and the thing invariant 6 protects; share mode buys nothing there and costs a whole class of Windows flakes. Alternatively treat the sharing violation like the exists error. About +2 LOC; every Windows private-file writer is affected, and all of them hold the handle for microseconds.
- Host Verification Command: `cargo test --locked -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon -- --test-threads=8`, looped twenty times on a Windows runner.

### F2 [P1] [static-inference] [novel] Cancellation has no bound and can park a turn thread at 0 CPU
- Location: `crates/polyclave-os/src/unix.rs:225-228`, `crates/polyclave-os/src/lib.rs:265-268` and `278-282`, consumer `crates/polyclave-core/src/runner.rs:740-745`.
- Problem: `Process::cancel` returns Ok without signalling, and the guard thread sends SIGTERM then SIGKILL to its own group while discarding both results (`unix.rs:490-512`), so the only real lever is closing the control pipe. The runner then calls an unbounded child wait (`runner.rs:742`, `unix.rs:243-252`) and reaches the bounded kill path only if that wait returns an error, which it never does while blocked. A refused group signal, EPERM in a restricted sandbox or ESRCH after re-parenting, leaves the wrapper parked in two terminal park loops (`unix.rs:527-530,556-562`) whose only exit is a successful self-group SIGKILL, so the turn thread blocks forever: no CPU, the slot still registered, the turn row still running, and cancel returning Ok while nothing happens. That matches the reported released-worker hang, whose helper times out at 20 s while the blocking join outlives it and hangs the whole binary.
- Action and Blast Radius: add a bounded wait, a try-wait loop with the five-second discipline already used at `unix.rs:86,284-315`, and in `runner.rs:740-745` always fall through to the bounded `kill_and_wait_child` (`unix.rs:317-406`) on timeout. Report a refused signal instead of discarding it (`507-509`), and replace the final park (`558`) with a bounded park plus a hard exit. About +25/-6 LOC; the cancel path of all four vendors, today the only unbounded control-plane wait. No invariant is touched, and a fail-closed path would terminate instead of hanging.
- Host Verification Command: `cargo test --locked -p polyclave-core --test worker released_worker_cancels_without_correction_and_removes_only_turn_files -- --nocapture`, which must finish well under 20 s.

### F3 [P1] [static-inference] [novel] The 128 KiB report cap is unreachable behind the 64 KiB body cap
- Location: `crates/polyclave-adapters/src/mcp.rs:807` versus `219-223`.
- Problem: the tool accepts a report of up to 128 KiB, which plan section 2.2 and every dispatch prompt state, but the body reader enforces 65536 bytes and returns 413 PAYLOAD_TOO_LARGE (`807-810`) before JSON parsing, so the tool-level limit is never consulted. The Worker sees a bare 413 instead of a Rejected tool text, and a review Run with nothing else to submit ends without a receipt. No test covers it, since `tests/mcp.rs:75` and `883` use the constant only for reading responses. Three longer drafts of this report were rejected by that transport during this session, which is the finding reproducing itself.
- Action and Blast Radius: raise the cap above the largest accepted payload (160 KiB is safe on a loopback-only, bearer-authenticated, Origin-rejecting endpoint), or lower the documented cap and amend the plan; add a test that submits a 100 KiB report and asserts a stored report of that length. About +2/-1 LOC plus a test; one endpoint and one tool, no invariant involved.

### F4 [P2] [static-inference] [novel] Windows `scope_subtree` ignores its root and the marker
- Location: `crates/polyclave-os/src/windows.rs:947-955`; consumer `cli_provider.rs:889-899`.
- Problem: the Unix version walks the parent-pid tree from the root; the Windows version takes no marker, uses the root only as an exclusion filter, and upgrades an arbitrary weak entry of the global scope-jobs map (`951`). With two or more concurrent Hub turns it can return another turn's processes. The effect is masked today only because the probe filters by marker (`cli_provider.rs:849-865`), so foreign pids merged into the baseline at `894-898` can never appear in this turn's own sample. The contract documented at `windows.rs:942-946` is still wrong, so any future per-turn kill or CPU attribution would be silently cross-turn.
- Action and Blast Radius: key the job lookup by marker, or map the root pid to its job, so a foreign job is unreachable; about ten lines; Windows liveness only. The user-visible effect needs host verification.

### F5 [P2] [static-inference] [novel] `CommandTree::drop` aborts the whole process on any drain error
- Location: `crates/polyclave-os/src/windows.rs:511-519`; failure surface `477-508`.
- Problem: the drain can fail from member enumeration (`481`), job termination (`482`), the wait (`485`) or the accounting query (`492-500`), all of which are transient-error territory. Drop then calls process abort, turning one failed child teardown into daemon death, taking every concurrent Run with it and leaving state mid-write. The stated rationale fits the mirror path, but the abort sits in the generic runner used by `cancellable_output` (`stage.rs:72`).
- Action and Blast Radius: stay fail-closed without aborting: close the job handle, which already terminates on close (`886-899`), return the error and let the mirror path decide, or make abort an explicit spawn parameter. About +10/-4 LOC; Windows only, but one failed git command versus a dead daemon is a large difference.

### F6 [P2] [test-evidenced] [novel] A Worker may bind and accept inbound on any loopback port
- Location: `crates/polyclave-adapters/src/claude.rs:596-601` versus `602-619`.
- Problem: bind and inbound allow any loopback port while outbound loopback is narrowed to the MCP port, the twenty-port dev window and the dsh ports (`393-412`). The intent recorded at `lib.rs:861-865` is a twenty-port box, and binding is the half that is missing, so a Worker can squat a port another component expects and serve content on it. Tests pin only the outbound side (`worker.rs:2420-2495`).
- Action and Blast Radius: narrow bind and inbound to the set already computed for outbound, and add positive and negative controls to `worker.rs:2358`. About eight lines; every Worker and Hub launch. Assert with the real CLIs first in case a fixed helper port exists. Tightening only.

### F7 [P2] [static-inference] [novel] Proxy rules pin the port but discard the validated host
- Location: `crates/polyclave-adapters/src/claude.rs:225-247`.
- Problem: the host character class is validated (`238-243`) and then dropped, so the rule admits every remote host on the proxy port. Ports 80, 443 and 53 are already open to any host (`616-618`), so the marginal gain is small, but the validation implies an intent the rule does not enforce, and this helper is the only place where proxy configuration becomes policy.
- Action and Blast Radius: emit a host-and-port rule for validated names and keep the any-host form only for literal IPs; verify on the host that a real claude or agy run through the proxy still connects, since some clients connect by resolved IP. About six lines; proxied networks. Needs host verification.

### F8 [P2] [static-inference] [novel] No per-Run egress switch for claude, agy or dsh
- Location: `crates/polyclave-adapters/src/claude.rs:422-434` and `602-619`; contrast `codex.rs:45-55`.
- Problem: network access is enabled for every vendor in the profile builder, and the only per-Run network control anywhere is the codex flag. An offline blind review on three of four vendors therefore rests on prompt discipline and self-reporting, which is what this batch relies on; a prompt-injected Worker has a default exfiltration channel; and for agy the profile also leaves the user keychain directory readable (`34-39`, exemption at `550-553`). This is deliberate and not an invariant violation, since the CLIs need egress, so it is recorded rather than condemned.
- Action and Blast Radius: one per-Run field, full or none, defaulting to full with no behaviour change, threaded into the profile spec and the codex flag, about twenty lines plus a per-vendor test, which makes offline comparisons and the reviewer deterministic. Record for Batch 9 that a read-only manager session with no network is the cheapest hard guarantee. Default unchanged without the author's decision.

### F9 [Cut] [static-inference] [novel] Dead production code and test-only public surface
- Location: `desktop_idle_secs` with `parse_ioreg_hid_idle_secs` and its test at `unix.rs:1261-1301` and `windows.rs:1272-1296`, exported at `lib.rs:31`; `acp::translate_update` at `acp.rs:169-176`; `ManagedChild::spawn_in_parent_group_scoped` at `lib.rs:148-153`; and the test-only wrappers `permission_answer` (`acp.rs:626-628`), `dsh_args` and `dsh_args_with_patch` (`dsh.rs:114-127`), `prepare_hub_home_without_migration_for_test` (`lib.rs:321-330`).
- Problem: `desktop_idle_secs` has zero callers anywhere beyond its own test (`unix.rs:1299`) and carries an ioreg subprocess path. `translate_update` is tests-only, because the bridge re-implements the identical mapping inline with redaction (`acp.rs:1215-1244`), so the dead copy is also a divergence hazard on a redaction path. `spawn_in_parent_group_scoped` has no call site. The wrappers are public functions on the two most security-sensitive modules, invisible to clippy because tests use them. Keep `worker_tool_definitions`, which another crate asserts (`job_branch_tests.rs:29`).
- Action and Blast Radius: delete all but `worker_tool_definitions` and resolve `translate_update` to a single copy. About minus 110 to 130 LOC including their tests, zero behaviour change and zero invariant impact, since nothing here performs a check.

### F10 [Cut] [static-inference] [novel] `parse_agy` print-mode branches are unreachable
- Location: `crates/polyclave-adapters/src/agy.rs:95-110` and `121-181`.
- Problem: every agy path goes through the bridge (`runner.rs:874`, `cli_provider.rs:584-604`, and the reviewer), and the bridge is the only writer of the format the parser reads, emitting exactly four event shapes (`acp.rs:1180,1188,1226,1236,1467,1491,1273`). The event arm (`agy.rs:73-120`) is therefore live, the step-update arm (`95-110`) is never emitted, and the whole type-based fallback chain (`121-181`) can only fire if print mode returns. The worker still deletes that mode's leftover MCP config (`28-29`), a mode that no longer exists.
- Action and Blast Radius: delete `95-181`, about 90 LOC, plus the stale removal. Guard by re-running one real agy Hub turn, since removing a fallback can mask vendor drift, though an untranslated shape already fails loudly on an unknown stop reason.

### F11 [P2] [static-inference] [novel] Create-new idempotency hand-rolled four times and missing once
- Location: `main.rs:305-312`, `daemon.rs:120-127`, `codex.rs:94-100`, `adapters/src/lib.rs:238-249`; the gap is `adapters/src/lib.rs:448`.
- Problem: the write is create-new on both platforms, so every caller that may run twice reproduces the exists-and-is-regular-file dance with different conditions. The Hub migration marker has no tolerance at all: the check at `416` and the write at `448` are separated by the whole migration, so two processes preparing the same hub home concurrently, a Hub turn and a one-shot reviewer starting together, make the loser fail with the exists error, and that error propagates into a turn that cannot start.
- Action and Blast Radius: move idempotency into the write helper, tolerating the exists error when the entry is a regular file owned by the current user and keeping the 0600 and DACL guarantees, then delete the copies and close the gap. About minus 20 plus 8 LOC; keep the regular-file-or-refuse check (`main.rs:309-313`).

### F12 [P2] [test-evidenced] [novel] The 240-line missing-session classifier is a phrase thesaurus
- Location: `crates/polyclave-adapters/src/acp.rs:796-1037`; consumer `1428-1458`.
- Problem: 242 lines decide whether a session-load error means the thread is gone, through eight wrapper prefixes, eighteen subject phrases, seven predicates, twelve tail labels and a thirty-word deny list (`1001-1031`). It is fail-closed and thoroughly pinned, with ten positive and about sixty-five negative cases at `acp_bridge.rs:1484-1533` plus a misleading-error-data test, but it is the second-largest construct in the file, must be re-reasoned on every vendor bump, and turns any wording change into a grammar edit. Nothing is wrong today; it is the least-leverage 240 lines in the slice.
- Action and Blast Radius: defer to the Batch 9 provider refactor, then keep the code allow-list and the no-newline and not-auth guards and match a small table of exact code and message prefixes harvested from the host, extending the existing pinning test. About minus 180 LOC, with the preserved property identical: unknown or ambiguous never counts as missing.

### F13 [P2] [test-evidenced] [novel] Per-UID temp directory shared by every concurrent Claude Run
- Location: `crates/polyclave-adapters/src/claude.rs:717-728`.
- Problem: the Claude Bash tool writes shell state under its own per-user temp directory regardless of TMPDIR, so that directory is a write root for every Claude worker, outside the worktree and outside the per-turn scratch used elsewhere, which is in the write roots for agy and dsh (`730-737`). Two concurrent Runs share it; `worker.rs:1395` pins that this directory is allowed and a sibling is not. A buggy or malicious Worker can plant files another Worker or a later Run reads, and leftovers accumulate because turn-file cleanup does not touch it (`runner.rs:989-994`).
- Action and Blast Radius: there is no cheap profile fix, since the path is CLI-hardcoded, so record it as a documented isolation gap and consider sweeping entries older than the Run at completion, about +15 LOC. Do not remove the exception, or Bash breaks inside Seatbelt.

## Not Checked

- Windows is static-only: F1, F4 and F5 were read, not executed; F1 needs a Windows runner with at least eight test threads, and F4 needs two concurrent Hub turns.
- No real vendor CLI was launched, since all four are prohibited here; payload shapes are accepted as documented, and F10 and F12 depend on that, so re-check against a live run before deleting anything.
- No test was executed: strictly read-only, with no build, test or clippy. Test-evidenced means the assertion exists at the baseline and was read, not that it passed. The macOS Seatbelt tests need nested sandbox permission on the host.
- The zero-CPU hang was not reproduced; F2 is a static argument plus consistency with the reported symptom, and the trigger is inferred. The fix stands regardless.
- Not audited, being other slices: the runner beyond the cited calls, the PR gate, the Hub CLI provider beyond the liveness probe, the daemon binary beyond the two F1 sites, and the whole store, mesh and UI surface. No web access was used.

VERDICT: REQUEST CHANGES