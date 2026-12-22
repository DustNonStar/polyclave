# Merge reviewer and planner · Codex → Claude · 2026-12-21

## Current handoff · paused by user

2026-12-22 00:01-05:00 · Round 11, docs only, paused. [Feature gates](docs/superpowers/plans/v5/59-audit.md) and [53 findings](docs/superpowers/plans/v5/59-findings.csv) at 95fd452b supplement the original 414 tracks. Use the [roadmap](docs/superpowers/plans/v5/58-roadmap.md) by feature. No activation, controller change or runtime delivery. On authorized resume, inventory the actual host first. For each slice filter by owner and related modules, recheck reachability and carry counterexamples into the replacement. Restrict any unsafe live action immediately. Verify dispatch ownership, retries and recovery before unattended writes. Check exact combined target and all ticket members before settlement. Record evidence per finding. Follow [D50 §9](docs/superpowers/specs/v5/50-durable-execution.md) for isolated replay, then a bounded Polyclave pilot with final merge reserved to the designated reviewer. No automatic expansion of authority.

Claude is the designated successor. Read this section, AGENTS.md, NEXT.md, the current state and latest verdict in HANDOFF.md, PLAN-ISSUES.md and docs/lessons/reviewer.md. The user will discuss research separately. Wait for explicit resumption before opening a Ticket, dispatching a Run or starting a timer. Keep Gemini App on standby. Do not restart the inherited daemon or launch vendors outside Runs.

### Control and recovery

- Local Hub s51f53f46. At last observation the project was external_hub, control_epoch 2, primary_controller_label Codex. This handoff is documentation only. On resumption verify the actual controller, confirm no other scheduler is dispatching, then use the D36 control transition with the observed epoch and verify Claude ownership before dispatch. Never impersonate the previous controller.
- Use git status -sb, git log -6 --oneline, git worktree list and the local MCP list_sessions and list_tickets. Check exact code SHA on macOS, Windows and privacy separately from documentation commits. Do not resume historical active tickets by title.
- Read-only fallback for recent work and active Runs on the Mac:

```sh
sqlite3 -readonly "$HOME/Library/Application Support/polyclave/polyclave.sqlite" "SELECT control_mode,control_epoch,primary_controller_label FROM project_control_state; SELECT id,status,runs_used,max_runs FROM tickets ORDER BY created_at DESC LIMIT 6; SELECT id,status,model,result_sha FROM runs WHERE ticket_id='tc744c718' OR status IN ('pending','running');"
```

### Delivery state and remaining scope

- D36 minimal ownership and cancellation shipped at 0e8f968. The inherited local service on port 4310 runs the D36 build. Do not assume the newer MCP tools are live. Check the connected schema before use. Deployment and live authentication tests remain separate decisions.
- D35 delivery preview 93999ac, trusted scan f01f223, create-only Git push 9232b31 and candidate CI evidence dd3a7aaf are merged and settled. Ticket tc744c718 is closed at c0e08461 (5/5 Runs). Its plan is docs/superpowers/plans/2026-12-21-d35-ci-status.md. HANDOFF.md records the accepted SHA, checks and settlement. Review evidence stays in the local Run ledger.
- Remaining D35 proposals include ticket-bound get_ci_failure with separate log permissions, isolated host checks, merge/settlement and cleanup, deferred Hub messaging and external-client acceptance. Consult design 35 §5–6 and the latest user direction before planning. No follow-up job is authorized by this document.
- When resumed use the roster in NEXT.md. AGY Worker gemini-helium-xhigh and independent AGY Reviewer claude-sonnet-5-5-medium with review_only=true, no separate effort. If quota is exhausted report it and wait for the user. Do not switch accounts. Keep branch flow, original commits, trusted privacy scans, evidence and attribution per AGENTS.md.

### Handoff checks

- Zero pending or running Runs at handoff. No outstanding review report for tc744c718. No follow-up dispatch. The project pause is an instruction to controllers. No global pause switch or controller change was issued.
- Codex was authorized to decide CI reruns. This authority does not transfer automatically. Check current authorization before any remote write. Candidate run 50769451959 passed on attempt 2. If the fake MiniMax PID failure recurs, see HANDOFF.md before treating it as a code regression or rerunning.
- The isolated worktrees are removed. Temporary evidence under /private/tmp/polyclave-hc/ includes d35-c0e0846.log and gate-d35-c0e0846.test. Use scripts/lead/gate.sh from the main checkout to reproduce on a fresh label. Keep other worktrees and any unrelated historical tickets untouched.

## M02 evidence and remaining work

| Slice | Evidence | Boundary |
|---|---|---|
| 1 · Codex Run and Hub | 38a90bb, local and remote plugin switches | Synthetic launch checks |
| 2 · One-shots | f203cbf, Codex plugin switches and Claude strict MCP | No proof of effective vendor inventory |
| 3 · Hub and Manager | 48b78af, host lists and dispatch use checked roles | Also repaired listener stall timing and test re-entry. Original CI trigger uncertain |
| 4 · Worker and Reviewer | cde558f, active Run scope and role catalogs | Only the Polyclave host endpoint |
| 5 · ACP | c444b48, pre-prompt refusal and session consistency | Omitted IDs on dedicated pipes remain compatible. Permission requests cover only mediated actions |

All five listed slices are merged and settled. M02 remains incomplete. No live vendor acceptance or deployment should be inferred from CI. The user authorized the D36 service upgrade separately. Review [open evidence gaps](docs/handoff/open-follow-ups-2026-12-20.md) before relying on an installed version.

Gemini App scheduled read-only MCP access was demonstrated. Its network approval prompts and divergent Git histories motivate host delivery. Preserve native commits and never reconstruct them through a file API.

## Workflow only after explicit authorization

- Write one 2–3 Task plan with exact paths, model settings, acceptance through a real entry point and a bounded budget. Use the roster in NEXT.md and avoid duplicate dispatch. Stop for a direction decision.
- Require early and final code SHAs. Verify commit range, changed tests and attribution. Start one full isolated host gate alongside independent review using AGENTS.md. Reviewers use bounded relevant checks. Mechanical corrections follow the evidence rule in AGENTS.md. Preserve the original verdict. Check UI at 1440 and 375 × 812 for UI changes.
- Keep the shared checkout on main. Create a fresh lead branch from reviewed commits in a separate worktree. Port changes by diff when needed, never copy whole files or rewrite published history. Attach the lead report. Run scripts/privacy-scan.sh before every push, including deletion. Require exit 0 and clean output. Verify native macOS, Windows and privacy on the exact candidate. No sleeps or polling in a turn. Pause checks on handoff.
- Merge only after checks and authorization. Rotate the prior job verbatim into docs/handoff, update the index and current state, and record the verdict. Confirm main before settling each Ticket against its actual merged SHA through the local settlement endpoint and closing done via the lead interface. Verify all Run receipts. Retain evidence if reconciliation fails. Remove only confirmed merged refs and your own clean worktrees. Do not restart the inherited daemon.

## Non-negotiable limits

- Never use RunPod, including read-only calls. Copy the [current dispatch text](AGENTS.md#github-mcp-and-runpod) into **every** lead and downstream prompt. Discard the old blanket GitHub MCP ban when adapting historical plans.
- Gemini Neon may read GitHub MCP data for `DustNonStar/polyclave`. For CI, match the candidate SHA to macOS, Windows and privacy results. Record the run IDs and conclusions or report exactly which evidence is missing. Reading status grants no permission to rerun CI. While paused, do not start work or write remotely.
- After explicit designation and resume, apply the merge reviewer row of the role table. An independent Reviewer Run never inherits that authority. In the Gemini App use the built-in git MCP for approved pushes after the scan. Keep vendor tool isolation unchanged.
- No real vendor launches outside Runs or paid probes without the user's approval. Use synthetic fixtures under /tmp/polyclave-hc/. Stop only processes you started.
- Never copy credentials from isolated homes into user logins or point vendor apps at isolated homes. Never touch isolated-homes/mcode-reviewer/auth/, ~/.minimax, ~/.minimax-code/install.json or .mcode-active. Never print secrets or send them in chat.
- Respect the Gemini App permission rules in AGENTS.md. No force push, unapproved external actions or silent fallback. Use the acting vendor’s official trailer in AGENTS.md rule 6. Report merges, real blockers and decisions in Chinese.
