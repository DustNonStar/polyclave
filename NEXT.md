# Development order · 2026-12-18

**Code baseline:** M00 (MiniMax Code and mmx in every role) is merged. A-class batches 1–6 are merged; of the five follow-up groups from the [astra review](docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md), groups 1, 2 and 4 are fixed. Reviewer isolation follow-ups (shell, MCP, mcode tools) are merged. Current job state is in the "Current state" block of `HANDOFF.md`.

## Order (user, 2026-12-18)

The user chose to finish the A-class items first and then build feature by feature, instead of completing every module layer by layer. Full text: [roadmap, current order](docs/superpowers/plans/v5/58-roadmap.md).

1. **Finish A-class.** Group 3 (stop evidence and retention, merged 35e5e96), then `stall-watch` (merged 6300b51) (the host ends a stuck command inside a Worker turn; user, 2026-12-18; [work list](docs/superpowers/plans/2026-12-18-polyclave-v5-stall-watch.md)), then group 5 (recovery, concurrency and usability), split into two jobs: `a-recovery` ([work list](docs/superpowers/plans/2026-12-18-polyclave-v5-a-recovery.md): S5a-C08, S3-C04, S3-C10) and `a-config-notify` ([work list](docs/superpowers/plans/2026-12-18-polyclave-v5-a-config-notify.md): R36, S3-C05, R70), each dispatched only after the user picks it; then the loose gaps. Fix small issues found in daily use alongside: settlement cannot handle squashed Run commits, Hub HostToolsOnly turn loss, `profile_models` passes the unfiltered dsh patch to `--dump-config`.
2. **M02 tool safety floor.** Every vendor's Runs, Hub turns and one-shots start without the user's MCP servers; after start, compare the actual tool list with the grant and terminate on a mismatch. The unified MCP entry stays in M10.
3. **M09 Manager base (old Batch 9).** Starts when A-class is done; B- and C-class items are handled with the features that need them.
4. **M10 tools, memory and context.** Unified MCP entry, layered Skill/MCP loading, per-task grants by the lead or a Manager with risk tiers ([spec 03](docs/superpowers/specs/v5/03-tools.md)).
5. **M11 onward** by the roadmap dependencies. At the end of each stage, check a fresh-user install: clean HOME, no MCP or Skill setup, main path works.

Each job still starts only when the user picks it. Workers run host checks while coding; the host gate stays independent.

## Done job · `m00-oneshot-sandbox` (user, 2026-12-16; merged 2026-12-16, Task 3 real check by the merge reviewer)

mcode and agy one-shot reviewers and council seats run under Seatbelt, fail closed without isolation, council seats get a read-only snapshot. Work list: [m00-oneshot-sandbox](docs/superpowers/plans/2026-12-16-polyclave-v5-m00-oneshot-sandbox.md).


## Done job · `m00-mcode-perm` (user, 2026-12-16: "Send to the lead"; merged 2026-12-16, Task 3 real check by the merge reviewer)

The m00-mcode-hub real check found that mcode starts in its own `auto` permission mode and decides every tool itself, so Polyclave's permission policy is never applied to it in any role, and the PR Gate one-shot reviewer has no sandbox. It also found that a sound mcode review fails to parse because the reply has text before the JSON. Fix both. Work list: [m00-mcode-perm](docs/superpowers/plans/2026-12-16-polyclave-v5-m00-mcode-perm.md).

## Done job · `m00-mcode-hub` (user, 2026-12-15; merged 2026-12-16, Task 3 real launch check by the merge reviewer)

MiniMax-M4 can be chosen as Hub, Manager, PR Gate reviewer and council seat; the user signed in `hub-homes/mcode`. Work list: [m00-mcode-hub](docs/superpowers/plans/2026-12-15-polyclave-v5-m00-mcode-hub.md).

## Done job · `m00-mcode-worker` (user, 2026-12-15; merged, Task 4 passed)

The user decided that MiniMax-M4 may take every role DeepSeek Flash takes (spec 31, M09). This job makes it a coding Worker; `m00-mcode-hub` (Hub, Manager, PR Gate reviewer, council seat) follows after it merges. Work list: [m00-mcode-worker](docs/superpowers/plans/2026-12-15-polyclave-v5-m00-mcode-worker.md). New Ticket, budget 6 Runs: three Workers `agy` / `gemini-4-hydrogen-medium`; one `review_only` review by `claude` / `claude-sonnet-5-5` (`medium`); up to two fixes. The user said on 2026-12-15 that M4 needs no more model evaluation ("不用继续测试m4模型了，可以直接接入了"), so the second M4 review is dropped. Then [m00-mcode-hub](docs/superpowers/plans/2026-12-15-polyclave-v5-m00-mcode-hub.md) after this job merges. No codex. Gemini commits use the AGENTS.md co-author line.

## Done job · `m00-mcode-acp` (user, 2026-12-15; merged, Task 3 passed)

`m00-mmx-text` merged (`2ec0ddb`), and MiniMax-M4 passed the blind C1 eval in the MiniMax Code desktop app (`3dc9ab0`). Next, make M4 a read-only Reviewer through `mcode acp`. Work list: [m00-mcode-acp](docs/superpowers/plans/2026-12-15-polyclave-v5-m00-mcode-acp.md).

Tasks 1 and 2 merged 2026-12-15 (verdict in `HANDOFF.md`). Task 3 passed 2026-12-15: real review_only Run r94bb7395 on MiniMax-M4 returned a valid APPROVE after the launcher-marker sandbox fix 829a6c3. mcode may now be used for review_only Runs; the daemon must run a build at or after 829a6c3. Then: new Ticket, budget 4 Runs; Workers `agy` / `gemini-4-hydrogen-medium`; review `claude` / `claude-sonnet-5-5`; no codex; Gemini commits use the AGENTS.md co-author line.

## Done job · `m00-mmx-text` (user, 2026-12-15; merged `2ec0ddb`)

M00 starts. The user signed `mmx` in to the MiniMax subscription (OAuth, `cn` region, TokenPlan; the user has used `MiniMax-M4`). Build the minimal text path from [the work list](docs/superpowers/plans/2026-12-15-polyclave-v5-m00-mmx-text.md): two Tasks, Workers `agy` / `gemini-4-hydrogen-medium`, review `claude` / `claude-sonnet-5-5`. New Ticket, budget 3 Runs (two Workers, one review); ask the user before extending. Branch `lead/m00-mmx-text` from the latest `main`; if the lead shell cannot create it, give the Run result branches and SHAs in the ready line. Workers never run the real `mmx`; the merge reviewer runs the opt-in real check. Other modules stay on hold; do not use codex. Gemini commits use the AGENTS.md co-author line.

## Done job · `m00-product-nits` (user, 2026-12-15; merged `83f1534`)

`m00-docs` merged on 2026-12-15 (`424c5d7`, `e1b2c6a`; verdict in `HANDOFF.md`). The user authorized one more small job so that a Gemini commit carries Google's co-author identity. Everything else stays on hold; do not use codex.

New Ticket, budget 2 Runs (one Worker, one review). Branch `lead/m00-product-nits` from the latest `main`; if the lead shell cannot create it, say so in the ready line and the merge reviewer builds it from the Run result branch.

| Worker | Allowed paths | Commit message |
|---|---|---|
| `agy` / `gemini-4-hydrogen-medium` | `PRODUCT.md` | `docs(product): state the mcp-lead and WebView acceptance status precisely` |

- **Task.** Fix the two follow-up nits from the `m00-docs` merge review in the real-environment acceptance line of `PRODUCT.md` (currently line 45), using only the verification table in `README.md`:
  1. `polyclaved mcp-lead` is listed as passed, but the table only says it connects a lead client to the local daemon using its token. Move it out of the passed list, or describe exactly what the table says.
  2. The earlier "installed WebView" item was dropped. Say plainly whether the table covers it (desktop UI flows on real devices) or that it is still pending; do not claim more than the table shows.
  Change nothing else.
- **Attribution (user, 2026-12-15).** End the commit message with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`, as AGENTS.md rule 6 records. No other attribution line.
- **Review.** One `review_only` Run by `claude` / `claude-sonnet-5-5` (`medium`) before the ready line.
- **Checks.** Docs only: `scripts/privacy-scan.sh` must print `clean`.
- **Done.** Post `ready for merge review: lead/m00-product-nits @ <sha>` (or the Run result branch and SHA) with the report text for `HANDOFF.md`.

## Done job · `m00-docs` (user, 2026-12-14; merged 2026-12-15)

The user authorized one small M00 documentation job so that DeepSeek and Gemini each deliver a commit. Everything else above stays on hold. Codex is out of quota: do not use it for this job.

Branch `lead/m00-docs` from the latest `main`. Two Tasks, one Worker Run each, one commit each. The Tasks touch different files and may run in parallel.

| Task | Worker | Tracks | Allowed paths | Commit message |
|---|---|---|---|---|
| 1 | `dsh` / `deepseek-official/deepseek-flash` | [S1-C13, S1-C16](docs/superpowers/plans/v5/57-tracks.md) | `docs/CLI-QUICK-START.md` | `docs(cli): align the quick start with the real CLI commands and state directory` |
| 2 | `agy` / `gemini-4-hydrogen-medium` | [S1-C15](docs/superpowers/plans/v5/57-tracks.md) | `PRODUCT.md` | `docs(product): bring the acceptance status in line with the verification table` |

- **Task 1.** Run `polyclaved --help` and the help of every subcommand the quick start mentions (`setup`, `status`, `stop`, `service install`, and any other), using a build of the current `main`. Correct every command, flag, default and state-directory path in `docs/CLI-QUICK-START.md` that differs from that output, and add any step a first-time user needs that is missing. Do not describe behaviour the help output does not show.
- **Task 2.** Compare the acceptance and real-environment statements in `PRODUCT.md` (including line 45) with the verification table in `README.md` and the merged acceptance results listed above. Correct only what is out of date; keep pending items pending.
- **Attribution in future jobs (user, 2026-12-15).** Gemini Workers add `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`; DeepSeek stays name only. See AGENTS.md rule 6.
- **Attribution for this job (user, 2026-12-14: name only; already committed this way).** DeepSeek and Gemini have no published official co-author address. Do not add a `Co-authored-by:` trailer for them and do not invent or borrow an address. Put one line in the commit body instead: `Written by DeepSeek (deepseek-flash) via Polyclave; no official co-author address exists, name only.` or `Written by Gemini (gemini-4-hydrogen-medium) via Polyclave; no official co-author address exists, name only.`
- **Review.** One `review_only` Run by `claude` / `claude-sonnet-5-5` (`medium`) over the whole branch before the ready line; it is heterogeneous to both Workers.
- **Checks.** Docs only: run `scripts/privacy-scan.sh` (must print `clean`). No Rust or UI checks are needed unless a Worker touches a path outside its row; that is out of scope and must stop the Task.
- **Done.** Append the report to `HANDOFF.md` on the branch and post `ready for merge review: lead/m00-docs @ <sha>`. The merge reviewer checks each change against the real help output and the README table, then merges.

## Models

Lead: Hub session `s51f53f46` on `agy-cli` / `gemini-4-neon-medium` (user, 2026-12-08).

Dispatch (user, 2026-12-18 late, "后续的任务试试 Gemini Helium，思考额度用 high"): Workers `agy` / `gemini-helium-high` / `high` (agy's new Gemini Helium; the effort is in the model id and passed as `reasoning_effort` `high`); reviews `dsh` / `deepseek-official/deepseek-flash` / `max`, `review_only`. A review never uses the same vendor and model as the job's authors; then use agy neon or `claude` / `claude-sonnet-5-5`. If a vendor hits its quota, stop and ask the user.
