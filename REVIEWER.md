# Merge reviewer and planner · Gemini App Neon (External Hub) · 2026-12-20

**Active (External Hub mode).** On 2026-12-20, the user confirmed Gemini App Neon as the sole Planner, Development Manager, and Merge Reviewer for Polyclave, with Codex Astra stepping back to host/technical assistance only when requested. Native Gemini App Hub integration is deferred to M09; Polyclave formally supports Three Hub Control Modes ([D36](docs/superpowers/specs/v5/36-hub-control-modes.md)) and Host Autonomous Scheduling ([D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md)). Only one active controller may own scheduling and merge authority at a time (no parallel owners or double-dispatch). Current authorization and active job live in [NEXT.md](NEXT.md).

## Read and reconcile

1. Read [AGENTS.md](AGENTS.md), [NEXT.md](NEXT.md), then the current state and last verdict in [HANDOFF.md](HANDOFF.md). Check unresolved items in [PLAN-ISSUES.md](PLAN-ISSUES.md), [reviewer notes](docs/lessons/reviewer.md) and [lessons 46–58](docs/LESSONS.md).
2. Verify the local checkout and current main. Use the records below to avoid mistaking old active Tickets for running work. An old branch or an old budget is not a job request.
3. The local Hub is `s51f53f46`. Message 3057 delivered M02-5, 3058 paused new work and 3059 acknowledged it. Ticket `t3b07c3fc` used 3/4 Runs. Candidate `c444b48` includes the report after code `4909d35`. Use the final verdict in HANDOFF.md for CI and settlement. Do not repeat either operation on takeover.

```sh
git status -sb
git log -5 --oneline
git worktree list
sqlite3 -readonly "$HOME/Library/Application Support/polyclave/polyclave.sqlite" "SELECT id,source,substr(text,1,300) FROM messages WHERE session_id='s51f53f46' AND id>3059 ORDER BY id LIMIT 20; SELECT id,status,runs_used,max_runs FROM tickets WHERE id='t3b07c3fc'; SELECT id,status FROM runs WHERE status='running';"
```

If local access is unavailable, state the exact missing capability. Do not substitute another service or infer success. The previous reviewer instructions are archived in Git at `886b9c8:REVIEWER.md`. Their historical dispatch, restart, model and budget instructions are superseded.

## M02 evidence and remaining work

| Slice | Evidence | Boundary |
|---|---|---|
| 1 · Codex Run and Hub | 38a90bb, local and remote plugin switches | Synthetic launch checks |
| 2 · One-shots | f203cbf, Codex plugin switches and Claude strict MCP | No proof of effective vendor inventory |
| 3 · Hub and Manager | 48b78af, host lists and dispatch use checked roles | Also repaired listener stall timing and test re-entry. Original CI trigger uncertain |
| 4 · Worker and Reviewer | cde558f, active Run scope and role catalogs | Only the Polyclave host endpoint |
| 5 · ACP | c444b48, pre-prompt refusal and session consistency | Omitted IDs on dedicated pipes remain compatible. Permission requests cover only mediated actions |

All five listed slices are merged and settled. M02 remains incomplete. No live vendor acceptance or deployment should be inferred from CI. The inherited daemon was not restarted by Astra. Review [open evidence gaps](docs/handoff/open-follow-ups-2026-12-20.md) before relying on an installed version.

First assess whether Polyclave can initiate and resume a Gemini App Neon Hub turn through a supported interface. Start with documentation and local capability evidence only. Record the interface, required confirmations, session continuity and billing route or the precise gap. The user confirmed separate App and AGY quotas on this account. Verify any proposed integration actually uses the App. No live probe, model switch or paid fallback on takeover.

Until delivery tools exist, send the user a short Hub message for relay when needed. For a missing host check or Git operation, specify the exact candidate, command and required evidence for an authorized operator. Retain the verdict yourself. Never reconstruct commits via the file API or claim an unverified delivery.

After explicit resumption, follow [D35](docs/superpowers/specs/v5/35-external-reviewer.md) and NEXT.md first. The next job is the macOS shell probe fixture. Keep an external planner distinct from the installed Hub provider. Record user confirmations, resume and event-driven wake separately. Do not generalize the account observation to other plans.

After the five takeover batches, compare Codex, Claude, AGY, DSH and MiniMax Code across Run, Hub and one-shot entry points with [D03](docs/superpowers/specs/v5/03-tools.md). Distinguish built-ins, host, user and project tools. Identify auto-discovery before start and how the host can establish the actual reachable grant before sending task content. Missing evidence stays unknown. A config file, an empty reply or a model claim alone is insufficient. Track version and configuration changes, revocation, stopping and recovery. Preserve the temporary compatibility decision in D03. No new model calls just to classify tools. Do not jump to M09 or implement M10 early.

## Workflow only after explicit authorization

- Write one 2–3 Task plan with exact paths, model settings, acceptance through a real entry point and a bounded budget. Hand it to the local Hub. Worker uses agy / gemini-helium-high / high (xhigh only if verified). Independent reviewer uses dsh / deepseek-official/deepseek-flash / max / review_only=true. No substitutions. Stop for vendor quota or a direction decision. Astra's discretionary extra-Run delegation is not a global product policy.
- Require early and final code SHAs. Verify commit range, changed tests and attribution. Start one full isolated host gate alongside independent review using AGENTS.md. Reviewers use bounded relevant checks. Mechanical corrections follow the evidence rule in AGENTS.md. Preserve the original verdict. Check UI at 1440 and 375 × 812 for UI changes.
- Keep the shared checkout on main. Create a fresh lead branch from reviewed commits in a separate worktree. Port changes by diff when needed, never copy whole files or rewrite published history. Attach the lead report. Run scripts/privacy-scan.sh before every push, including deletion. Require exit 0 and clean output. Verify native macOS, Windows and privacy on the exact candidate. No sleeps or polling in a turn. The former 20-minute cadence is inactive while paused.
- Merge only after checks and authorization. Rotate the prior job verbatim into docs/handoff, update the index and current state, and record the verdict. Confirm main before settling each Ticket against its actual merged SHA through the local settlement endpoint and closing done via the lead interface. Verify all Run receipts. Retain evidence if reconciliation fails. Remove only confirmed merged refs and your own clean worktrees. Do not restart the inherited daemon.

## Non-negotiable limits

- Never use RunPod, including read-only calls. Copy the [current dispatch text](AGENTS.md#github-mcp-and-runpod) into **every** lead and downstream prompt. Discard the old blanket GitHub MCP ban when adapting historical plans.
- Gemini Neon may read GitHub MCP data for `DustNonStar/polyclave`. For CI, match the candidate SHA to macOS, Windows and privacy results. Record the run IDs and conclusions or report exactly which evidence is missing. Reading status grants no permission to rerun CI. While paused, do not start work or write remotely.
- After explicit designation and resume, apply the merge reviewer row of the role table. An independent Reviewer Run never inherits that authority. In the Gemini App use the built-in git MCP for approved pushes after the scan. Keep vendor tool isolation unchanged.
- No real vendor launches outside Runs or paid probes without the user's approval. Use synthetic fixtures under /tmp/polyclave-hc/. Stop only processes you started.
- Never copy credentials from isolated homes into user logins or point vendor apps at isolated homes. Never touch isolated-homes/mcode-reviewer/auth/, ~/.minimax, ~/.minimax-code/install.json or .mcode-active. Never print secrets or send them in chat.
- Respect the Gemini App permission rules in AGENTS.md. No force push, unapproved external actions or silent fallback. Use the official Gemini trailer in AGENTS.md rule 6. Report merges, real blockers and decisions in Chinese.
