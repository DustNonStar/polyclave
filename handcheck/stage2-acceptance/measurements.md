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

## Not run

V1 Claude (needs a `Polyclave.Claude` token), V3/V4 (no `Polyclave.GitHub` tokens, no test repository), V5 (Tailscale Serve not configured, needs the phone).
