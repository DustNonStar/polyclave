# Stage 2 acceptance — measurements (partial run, 2026-11-28)

Fixtures: daemon state `/tmp/polyclave-hc/stage2-acceptance/state`, repo `/tmp/polyclave-hc/stage2-repo` (local, no remote), port 4310, real `codex-cli 0.172.0` and `Claude Code 2.1.332`.

## V1 — real CLI, MCP handshake, sandbox

| Run | Vendor | Result |
|---|---|---|
| `re141abb5` | codex | `done`, `result_source=agent`, `result_sha=ae69c637…`, 24 s |
| `r224db87a` | claude | `failed` after start + 2 corrections (0.6 s each), exit 1, detail empty (before fix) |
| `r688afa01` | claude | `failed`, detail `worker exited with status 1: Not logged in · Please run /login` (after fix) |

Claude cause: the Seatbelt profile denies Keychain reads, and the CLI keeps its login in the Keychain (`~/.claude/.credentials.json` absent). Same command outside the sandbox with the same isolated `CLAUDE_CONFIG_DIR` answers normally.

Sandbox probe with an equivalent profile (`sandbox-exec`): `ls ~/.ssh` → `Operation not permitted`; `curl https://api.anthropic.com/` → HTTP 404 (DNS through mDNSResponder and TCP 443 work); `security find-generic-password` → item not found.

## V2 — restart mid-run (codex Worker)

| Signal | Run | Daemon exit | Workers 3 s later | Settled state |
|---|---|---|---|---|
| SIGTERM | `rc95888eb` | 2.1 s | none | turn `cancelled/cancel`, attempt `cancelled`, run `needs_review` |
| SIGKILL | `r40a38efb` | 0.1 s | none | on restart: turn `interrupted/host_lost`, run `needs_review` |
| SIGKILL during streaming, then 2 restarts | `r570a114a` | — | none | run `needs_review` (sha `ba53120`) |

Page after the restarts, reloaded with the new loopback token: no `Running` card, no stale stream text, status bar `0 running · 3 to review`. 375 px: `documentElement.scrollWidth <= clientWidth`, no element with visible horizontal overflow.

## V1 — Claude re-run with the bound token

| Run | Vendor | Result |
|---|---|---|
| `r4243339c` | claude | `done`, `result_source=agent`, `result_sha=05c148f3…`, 24 s |

Token scan after the run: the exact token value and `sk-ant-` occur nowhere in the state dir, `daemon.log` or the fixture repo.

## V3 — real GitHub, two accounts, revise from `from_sha`

Test repository: private `polyclave-acceptance-sandbox`, `main` protected (required check `check`, 1 approving review), squash + auto-merge allowed. `bot_token` → owner account, `reviewer_token` → a second account with write access (verified with `GET /user` on each token).

| Step | Evidence |
|---|---|
| First gate `g5b0e49a4` | `failed` at preflight: `branch 'main' does not require at least 1 approving review` (fixture lacked the rule; added, then re-run) |
| Gate `ge3c1746f` (run `reb06cb31`, codex → claude reviewer) | PR #1 opened by bot, reviewer account `APPROVED` with `[agent-reviewer · claude/claude-sonnet-4-6 · e4f2939…]`, gate `awaiting_human_approval` |
| Gate `g8e77c28b` (run `r35e76eb8`, seeded defect `7 * 8 = 54` in `notes.md`) | reviewer `CHANGES_REQUESTED` @ `d0e6689` ("arithmetic error — 7 * 8 = 56"); Attempt 2 commit `262bce2` parent `d0e6689`; `git diff d0e6689 262bce2` touches only `notes.md`; `README.md` identical to Attempt 1; reviewer `APPROVED` @ `262bce2`; gate `awaiting_human_approval`, `revise_rounds=1`; attempts `1 superseded`, `2 completed` |
| I1 | one active gate per run at every check |

Screenshot: `v3-desktop-awaiting-approval-after-revise.jpg`.

## V4 — merge and auto-merge

| Branch | Evidence |
|---|---|
| A: approve `g8e77c28b` with PR #2 `CLEAN`, `check: SUCCESS` | PR #2 `MERGED` by the bot account (merge commit `4e8b356`), `autoMergeRequest` null, gate `merged` (`v4a-desktop-merged.jpg`) |
| B: approve `ge3c1746f` while PR #1 required check `IN_PROGRESS` (`BLOCKED`) | gate `auto_merge_armed`, PR #1 `autoMergeRequest {method: SQUASH}`; no `Run PR Gate` button; `POST /api/pr-gates/reb06cb31/run` and `/ge3c1746f/run` → 409, no new gate row (`v4b-desktop-auto-merge-armed.jpg`) |
| B: global Pause | PR #1 `autoMergeRequest` null on GitHub, gate `paused`, `auto_merge_armed=0` (`v4b-desktop-paused-disarmed.jpg`); 375 px gate card: `scrollWidth 375/375`, no visible overflow (`v4b-phone-375-paused-gate.jpg`) |

PR #1 is approved by both reviewer rounds but stays open: its last CI run was cancelled on purpose after the Pause check.

## Fix found during V3/V4 — re-running a stopped gate

`Run PR Gate` on a `failed` / `paused` gate POSTed `/api/pr-gates/<gate>/run` with an empty body → 409 `Request refused in the current state` (network log, both for `g5b0e49a4` failed and `ge3c1746f` paused). The server then takes reviewers from `manager` sessions of the repo; the fixture (like most setups) has none, so no heterogeneous reviewer is selected. After the fix the button opens the PR Gate dialog prefilled with the gate's repository and branch (`fix-desktop-rerun-dialog.jpg`); submitting it on the real daemon created gate `g8da71fd1`, which reused PR #1, was reviewed by claude and reached `awaiting_human_approval`.

Observation: a cancelled GitHub check is reported as `check 'check' (pending->failed)` and shown as `failed` evidence.

## V5 — Tailscale Serve, real phone, revoke

| Step | Evidence |
|---|---|
| Serve | `tailscale serve --bg 4310` → `https://<tailnet-host>.ts.net (tailnet only)`, proxy to `127.0.0.1:4310`; daemon restarted with `POLYCLAVE_TAILSCALE_ORIGIN` |
| Pairing | QR link `https://<tailnet-host>.ts.net/#pair=…`; device `d80994e53` (`ios`) with `peer_identity` set to the Tailscale login; the person reloaded the phone page without re-scanning (`last_seen_at` kept advancing) |
| Needs you on the phone | **failed first**: it opened an older failed Run (`r224db87a`), not the approval card, because Runs came before gates. Fixed in `8c6e997`; after reload the approval was reached and approved on the phone |
| Phone approval | gate `g8da71fd1` → `merged`; PR #1 `MERGED` by the bot account (merge commit `048eb09`); PR #1 was `CLEAN` (`check: SUCCESS`) before the approval |
| Revoke | desktop `Revoke` at 02:42:56Z → `revoked_at` set; the person reported the phone page showed the reconnect prompt at once; `last_seen_at` stayed at 02:42:44Z (before the revoke) |

No phone screenshots: the person did not send any. The desktop device list shows the Tailscale login, so it is not committed.

Observation: the daemon serves `ui/dist` without cache headers, so a browser kept running the previous JS after a rebuild until a forced refetch.
