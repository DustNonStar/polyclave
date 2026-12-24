# Handover to the new external lead · AGY Neon · 2026-12-23 UTC

> 2026-12-24 更新：本页保留历史操作清单。当前角色、模型、语言和范围以 [NEXT](../../NEXT.md) 为准。DeepSeek Flash Max 为唯一内部 Hub，Neon 外部监督，旧的外部主控接管步骤和合并权限不自动恢复。

The user moves the external lead from Claude to `gemini-4-neon-medium` in agy (2026-12-22, local date). Reasons: save the Claude quota for Workers, and see how higher-tier Workers do against the former ones. Development is **paused** until the user tells the new lead to start.

Read in this order: this file, [AGENTS.md](../../AGENTS.md), [NEXT.md](../../NEXT.md), the [stage 1 work list](../superpowers/plans/2026-12-23-stage1-single-repo-delivery.md), the end of [HANDOFF.md](../../HANDOFF.md). Reply to the user in Chinese. Repository docs, commit messages and Run instructions stay in English.

## 1. Who does what

| Step | Who |
|---|---|
| Plan, dispatch, rework, report to the user | Lead, Neon |
| Write code and tests | Worker Runs. `claude` / `claude-opus-5-6` / `medium` first. When the 5-hour Claude quota is used up, `codex` / `gpt-6.3-astra` / `medium`. The user approved this switch. Go back to Opus when the quota is back |
| Judge the code | One independent Reviewer Run per job, `agy` / `gemini-4-neon-medium` / `medium`, `review_only=true` |
| Full tests | Host gate `scripts/lead/gate.sh` and native CI |
| Merge | The lead runs the checklist in section 4. It is not a second code review. No model holds a merge reviewer role any more |

The lead never edits product code itself. Lead and Reviewer share the AGY quota: when it is gone both stop, tell the user. Never switch another vendor, model or account without the user.

The user decides: deletions, a new stage, model, vendor or account changes, secrets, daemon restarts, and what an approval means. Everything routine is decided by the lead and reported afterwards: small trial Runs, rework, CI reruns, raising a Run limit with the reason in HANDOFF.md.

## 2. Take over

0. Restart agy, or reload its Polyclave MCP server, so that it uses the installed command of 2026-12-23. `get_control_mode`, `push_branch` and `get_ci_status` must be in the tool list. If they are missing, the old program is still in use.
1. `git status -sb` is clean on `main`, `list_tickets` works, no Run is active.
2. `get_control_mode` for this repository. Expected: `external_hub`, epoch 3, label `Claude`. Anything else: stop and ask the user.
3. `set_control_mode` with `external_hub`, the observed epoch and the label `AGY Neon`. Read it again and note the new epoch.
4. Run `polyclaved wait --timeout-secs 5` once. It may answer at once with old finished Runs. Look at them only to see that they are old, then pass the cursor with `--ack`.
5. Wake test, before any work depends on it. Start `polyclaved wait --timeout-secs 60` as a background command and end the turn. Does agy start a new turn by itself when the command ends? If yes, use it as in section 3. If not, tell the user: after each dispatch the user says "continue", or the lead waits with `polyclaved wait` in the foreground. No sleep loops. This has never been tried with agy.
6. Report the results to the user and wait for the start.

## 3. One job

1. Work list section with 2 or 3 Tasks, exact paths, one test through the real entry point. Branch `lead/<job>` from the latest `main`.
2. `create_ticket` on Hub session `s51f53f46` with goal, allowed paths, forbidden actions, acceptance criteria, `max_runs`.
3. `dispatch_run` with `base_branch=lead/<job>`. Paste the fixed block from [scripts/lead/README.md](../../scripts/lead/README.md) and the RunPod and GitHub text from AGENTS.md into every Run. Tell Workers: finish the whole Task, list host-only tests, no before and after comparison of whole packages, and never run `hub_close_cancels_active_workers_and_waits_for_settlement` or a filter that matches it (`settlement` does). It hangs in the sandbox and cost 60 and 10 minutes in this job.
4. `polyclaved wait --ack <cursor>` in the background, then end the turn. A wake is a hint: read the state.
5. The result is on `polyclave/<runId>`. Check that it descends from the job branch and stays in the allowed paths, then move the local job branch: `git branch -f lead/<job> <sha>`. The next Task starts from there.
6. After the last Task, at the same time: scan and push the branch, dispatch the review, run `scripts/lead/gate.sh <sha> <name>` in the background, watch CI.
7. Required findings go to one rework Run, together with small worthwhile optional ones. Ask the Worker to verify each finding first. Then review, gate and CI again on the new SHA.

What every review checks: correctness against the Task, function and logic errors, new problems, all callers, stops half-way, restart, concurrency, Windows, permissions, deletion, Git references and credentials, whether tests use the real path and fail without the fix, whether old tests became weaker, claims without evidence, simplicity (required or optional, naming the simpler form), and whether code does what its description says. Verdict: `APPROVE`, `APPROVE WITH NITS` or `REQUEST CHANGES`.

## 4. Merge checklist

Merge only if every line is true for the **same SHA**. If one is not, send the job back. Do not interpret.

- The last review of the job is `APPROVE` or `APPROVE WITH NITS`, and every required finding is fixed.
- The host gate ended with code 0.
- CI `check` is green in all eight jobs, and `privacy-scan` is green.
- For a change of the page: a browser check at 1440 and 375 px was done and nothing overflows.
- Only allowed paths changed. No test that was in `main` was removed or weakened, as the review states.
- `scripts/privacy-scan.sh` ends with code 0. Run it as its own command, never behind a pipe.
- `main` has not moved. If it has, bring the job onto the new `main` and check again.

Then, from the shared checkout on `main`: `git merge --ff-only <sha>`. Move the previous job section of HANDOFF.md verbatim to `docs/handoff/`, add the new one, commit, scan, `git push origin main`. Never `--force`. Afterwards settle and close the Ticket and delete the job branch and its `polyclave/<runId>` branches, locally and on the remote, once their work is in `main`.

Settling has no MCP tool yet. This reads the local token without showing it:

```sh
python3 - <ticketId> <mergedSha> <<'PY'
import json, os, sys, urllib.request
state = os.path.expanduser('~/Library/Application Support/polyclave')
token = open(state + '/local-auth.token').read().strip()
body = json.dumps({"merged_sha": sys.argv[2], "merger": "AGY Neon"}).encode()
req = urllib.request.Request(
    f"http://127.0.0.1:4310/api/tickets/{sys.argv[1]}/settle-lead-merge", data=body, method="POST",
    headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
print(urllib.request.urlopen(req, timeout=60).read().decode()[:1000])
PY
```

Then `close_ticket`.

## 5. What comes next

1. **Small fix, first job for Opus 5.6.** `TurnRunner::sweep_build_caches` in `crates/polyclave-core/src/runner.rs`: `partial` is true as soon as something was busy, also when another removal failed. With no bytes freed the failure is then never counted, so the user may get no notice. Use the rule of `BuildDirSweep::only_interrupted()`. Found by review Run r8219a43d. In the same job: make `hub_close_cancels_active_workers_and_waits_for_settlement` skip or fail fast where the sandbox blocks it, without weakening it on the host. First find out why it hangs.
2. **The host merges GitHub job branches itself.** Today the approval of a hosted job gate answers 409. The host can already review, scan, push, read CI and settle, but the steps are not joined. This goes ahead of the other stage 1 work. Plan it with jobs D and following in the work list: explicit gate kind recorded at admission, one durable step record per delivery, then the callers one by one. When it works, section 4 is no longer done by a model.
3. The rest of stage 1 in the work list. Then report to the user and stop. Stage 2 needs the user.

Needs a decision of the user before it is built: a change of the default gate kind for local projects, because an approval would then move the base branch instead of publishing a result branch.

## 6. Open points

- After 2026-12-24 01:29 UTC check that the sweep removed the build folder of Run ree9a4450 (1.1 GiB) and recorded the bytes.
- Tickets t771ac49e and tedcc7a1f cannot be settled. Keep `polyclave/rf0bc71fd` and `polyclave/rfe8204d4`.
- Three old gates wait: g76459b2b escalated, gc885aea5 and gc7eedca2 for a human. Do not approve them yourself.
- The daemon runs build 2694c8e8 since 2026-12-23 05:05 UTC on port 4310, as the temporary launchd job `local.polyclave.stage1.2694c8e8`. A reboot ends it. The installed `polyclaved` command is the same build. The ledger and both former programs are in the state folder under `backups/20261223-stage1`. The log is `daemon-stage1.log` in the state folder.
- The Codex service tier is `priority`. The user wants it off before 2027-01-01, when it starts to cost.
- Build caches stay until the disk is low, then one cleanup with the approval of the user.
- A path longer than 1024 bytes cannot be removed by the cleanup on macOS. It stays in place, nothing else is harmed.
- The user was told twice to replace the RunPod key that appeared in a tool output. Never use RunPod.

## 7. Comparing the Workers

Record for each Worker Run: minutes, required findings in the first review, rework Runs, failures in gate or CI. Compare only similar Tasks and say how many there were.

Baseline, `claude-sonnet-5-6` medium with review by `gemini-helium-high`, stage 0 and stage 1 job A:

| Job | Worker Runs | Minutes | First review | Reviews until approval |
|---|---:|---:|---|---:|
| s0-notify-recovery | 3 | 26 | request changes | 2 |
| s0-cache-reclaim | 3 | 76 | approve with nits | 1 |
| s0-ci-speed | 4 | 23 | request changes | 2 |
| s0-maintenance-effect | 2 | 26 | request changes | 2 |
| s0-remove-weekly-suggestions | 1 | 9 | approve | 1 |
| s0-worktree-reclaim | 2 | 46 | request changes | 2 |
| s0-disk-limit | 3 | 63 | request changes | 3 |
| s0-ci-split | 1 | 5 | approve | 1 |
| s0-ci-chrome-updater | 1 | 3 | approve | 1 |
| s0-trial | 1 | 2 | approve with nits | 1 |
| s1-lead-wait | 3 | 37 | approve with nits | 1 |

Failed and cancelled Runs are left out. Minutes are from dispatch to result and include waiting.

New models, s1-local-landing, review by `gemini-4-neon-medium`:

| Task | Worker | Minutes | First review |
|---|---|---:|---|
| C1 | `claude-sonnet-5-6` medium | 76, 60 of them on the hanging test | request changes, 3 required |
| C2 | `gpt-6.3-astra` medium | 6 | approve with nits, 0 required |
| Rework of both | `claude-opus-5-6` medium | 22, 10 of them on the hanging test | approve, 0 required |

The Reviewer changed at the same time as the Workers, so a difference in findings can come from the Reviewer too. One Task each proves nothing yet.
