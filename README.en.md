<p align="center">
  <img src="apps/polyclave-app/src-tauri/icons/icon.png" width="72" height="72" alt="Polyclave logo">
</p>

<h1 align="center">Polyclave</h1>

<p align="center">
  <strong>A lightweight, local-first multi-vendor coding-agent orchestration and verification hub</strong><br>
  <sub>Not an IDE — it plugs into your own editor and terminal, never trusts a single agent's self-report, and gates merges with host verification and cross-vendor review.</sub>
</p>

<p align="center">
  <strong>English</strong> · <a href="README.md">简体中文</a> · <a href="LICENSE">MIT License</a>
</p>

<p align="center">
  <sub>Co-developed by ChatGPT · Claude · DeepSeek · Gemini · MiniMax</sub>
</p>

<p align="center">
  <a href="#quick-start">Quick Start</a> ·
  <a href="#workflow-overview">Workflow</a> ·
  <a href="#core-capabilities">Capabilities</a> ·
  <a href="#supported-agents--platforms">Support</a> ·
  <a href="#advanced-configuration">Configuration</a> ·
  <a href="#documents">Documents</a>
</p>

---

Polyclave acts as an external control and verification layer over your machine, editor, Git repositories, and coding CLIs (`codex`, `claude`, `agy`, `dsh`): a **Hub** session plans and delegates, **Workers** execute in isolated per-task worktrees, and the **host** verifies every delivery against its own bare Git mirror (R1) before cross-vendor read-only review and exact-SHA human merge approval.

> This is **v5** (Rust daemon `polyclaved` + Tauri v2 desktop shell + TypeScript UI). The Node v4 prototype was removed in `01c8645`; see [the v5 design spec](docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md).

## Development status

The project has merged 8.4c and completed its audit and design review. The next priority is to verify [MiniMax Code](docs/superpowers/specs/v5/31-minimax.md) before assigning roles. [Cross-agent project matching](docs/superpowers/specs/v5/30-project-identity.md), authorized history aggregation and Tailcat-first connections remain planned. For current setup, see the [CLI quick start](docs/CLI-QUICK-START.md).

Human acceptance does not establish host verification, approval to merge or integration into the target branch. The [acceptance design](docs/superpowers/specs/v5/18-acceptance.md) describes the planned separate outcome and follow-up actions.

[Design chapters](docs/superpowers/specs/v5/README.md) · [Roadmap](docs/superpowers/plans/v5/58-roadmap.md) · [Audit and tracking](docs/superpowers/plans/v5/README.md)

## Core Capabilities

- **Not an IDE — plugs into your existing setup:** No built-in code editor, terminal emulator, or browser. It drives the vendor CLIs and APIs you already use without replacing your local workflow.
- **Zero trust in agent self-reports (R1):** A Run is never marked `done` just because an agent claims completion. The host checks the one-shot MCP receipt (`submit_result`) against its append-only bare mirror (`receive.denyDeletes`, `receive.denyNonFastForwards`), verifying exact SHA, base ancestry, and `Run-Id` trailers on every commit; `allowed_paths` scope is enforced at host staging commit (`commit_and_stage`) and the PR Gate scope check. Unknown states never upgrade to `done`.
- **Cross-vendor review & exact-SHA merge lock:** Automated preflight, disposable read-only review worktrees inspecting full-range diffs, configurable review modes (`Off`, `DailyHeterogeneous`, `TokenSaverBlind`, `MilestoneCrossReview`), three-tier evidence separation (R1 delivery vs. same-SHA CI vs. human judgment), `expectedHeadOid` merge locking, and instant global Pause auto-merge revocation.
- **Isolated retries over dirty restarts:** Each execution gets its own worktree and bare staging repo. If a Worker is cancelled or crashes while writes may still be in flight, that run attempt is marked `cancelled` or `superseded` and the next retry starts fresh from a clean base; only the affected Run is held.
- **Local-first privacy, mobile approval & cross-machine Mesh:** The daemon binds to `127.0.0.1` only, isolates vendor homes, and marks external GitHub/CI events as untrusted host observations. Supports Tailscale Serve QR pairing with instant device revocation, plus deny-by-default cross-machine Mesh dispatch using attenuated capability tokens inspired by `google/agentmesh`.
- **Durable local memory & log-driven evolution:** SQLite (WAL) + FTS5 local memory and session ledger, with workflow review and evolution triggered once real run logs accumulate.

## Workflow Overview

```mermaid
flowchart LR
  Hub["Hub Planning & Dispatch<br/>(API / CLI)"] --> Work["Isolated Worktree<br/>+ Host Staging"]
  Work --> R1["Host Bare-Mirror R1<br/>(SHA / Ancestry / Run-Id)"]
  R1 -->|Pass| Review["Cross-Vendor Read-Only Review<br/>(Full Diff + Same-SHA CI)"]
  R1 -->|Failed / Unknown| NeedsReview["needs_review<br/>(Accept / Retry / Fail)"]
  Review --> Gate["Desktop / Phone Approval<br/>(Locked to expectedHeadOid)"]
```

## Quick Start

For the CLI workflow without the desktop app, see the [CLI quick start](docs/CLI-QUICK-START.md).

### Prerequisites

- **Rust stable**, **Node.js 26** (for the UI build, matching CI), and **git**
- At least one supported vendor CLI installed and signed in on `PATH`: `codex`, `claude`, `agy`, or `dsh`

### 1. Build the UI

```sh
cd apps/polyclave-app/ui
npm ci --ignore-scripts
npm run build
```

### 2. Build the daemon and desktop shell

From the repository root:

```sh
cargo build --locked -p polyclaved -p polyclave-app
```

### 3. Run the daemon or desktop shell

- **Daemon only** (the startup line prints `http://127.0.0.1:<port>/` and the path of `local-auth.token`; open that address and paste the token, or set `POLYCLAVE_PRINT_TOKEN=1` to print a clickable `#token=` link once — that puts the token in the log and is for local development only):
  ```sh
  cargo run --locked -p polyclaved
  ```
- **Or desktop shell**: run `target/debug/polyclave-app`. It probes port `4310` and spawns the sibling `polyclaved` binary if none is running (closing the window keeps the daemon alive).
- **macOS, after every build**: run `scripts/dev-sign-macos.sh` before starting the daemon. It signs `target/debug/polyclaved` with a stable local certificate, so a Keychain "Always Allow" (Claude and GitHub tokens) survives rebuilds instead of prompting again.

## Supported Agents & Platforms

| Dimension | Support | Notes |
|---|---|---|
| **Worker / CLI Hub** | `codex`, `claude`, `agy`, `dsh` | Reads auth from `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `AGY_HOME` (or `GEMINI_HOME`), `DSH_HOME`, falling back to `~/.codex`, etc. |
| **API Hub** | DeepSeek & OpenAI-compatible endpoints | Supports streaming tool calls and durable reasoning replay |
| **Host Platforms** | **macOS**, **Windows** | Dual-platform native CI (`.github/workflows/check.yml`); Linux is unsupported; macOS uses Seatbelt to confine Claude Workers, while Windows has no Claude Seatbelt confinement |

## PR Gate Modes

Each repository also selects `merge_mode`: `human` (default) asks for approval, `direct` merges after checks, and `by_risk` merges low-risk changes and asks about high-risk ones. Automatic merge requires all reviews to approve, the exact R1-verified reviewed SHA, no scope violation, passing completed GitHub checks, and an unpaused host. High-risk rules include changes outside the Ticket's allowed paths, changes to an existing test, repository sensitive paths, and the host's existing size, automation, configuration, dependency and sensitive-directory rules. A designated merger always merges on GitHub; local-only automatic merging is not yet implemented. After a gate merges, its Ticket closes as done if no Run is pending or running and no other gate remains open.


PR Gate policies are configured via `/api/settings/review-policy` (global default and `auto_gate_on_done`) and `/api/settings/repo-scm` (per-repository overrides):

- **`single_account` (default):** Uses one GitHub token (`bot_token`) to push the branch, open a PR, and post a `COMMENT` review; merging uses the `expectedHeadOid` lock and the selected merge mode.
  - **Preflight refusal when approving review is required:** If the target branch's protection or rules require at least one approving review, `single_account` refuses in preflight before any push and directs you to enable protected-branch mode for that repository.
  - **Free-plan private repositories:** GitHub returns `403` when reading classic branch protection and branch rules on free-plan private repositories; preflight treats `403` as unknown and proceeds.
- **Protected-branch mode (per-repository):**
  - **Second account (`strict` / `second_account`):** Uses a separate `reviewer_token` to submit an `APPROVED` review at the exact head, then merges at `expectedHeadOid` under the selected merge mode.
  - **Designated merger (`designated_merger`):** Requests a review from the configured GitHub user (`merger_login`); your approval posts one comment and sets the gate to `awaiting_merger`, and that person merges on GitHub while the SCM observer verifies the merge against the reviewed head.
- **`local_only`:** For repositories without a GitHub origin (or explicitly set to `local_only`). Reviews directly from the host mirror without GitHub credentials, never pushes, and never opens a PR.
- **Apply branch protection on GitHub:** After explicit in-UI confirmation, `POST /api/settings/repo-scm/apply-protection` (requires protected-branch mode to be on for the repository and `confirm: true`; not exposed to MCP) enables or updates at least 1 required approving review on the base branch.
- **`auto_gate_on_done`:** Off by default; when enabled, the daemon starts at most one PR Gate when a Run is verified `done` and its Ticket declares at least one `allowed_paths` entry; a Run without declared paths (such as a direct request) receives an offer notice only.


## Worker sandbox and lead MCP

Codex Workers use `workspace-write`. Claude, `agy` and `dsh` Workers require the host macOS Seatbelt profile, which limits writes to the worktree, isolated vendor home and state temporary directory; `.config/gcloud` is denied. `agy` needs keychain reads and unrestricted loopback for its language server, including access to other local services. `dsh` uses the user's login and layers the user's headless model profile with a private patch that enables credentials; the host does not copy key values. `agy` serves as Worker, `host_tools_only` Hub and ACP PR Gate reviewer. `dsh` serves as Worker, Hub and PR Gate reviewer using the user's login and configured models.

External lead clients can connect over stdio with `polyclaved mcp-lead`. Run `polyclaved mcp-setup --json` to generate client configuration with `POLYCLAVE_TOKEN`; the bridge connects to the loopback daemon, with optional port and state directory configuration. Treat the generated token as a credential.

---

## Advanced Configuration

<details>
<summary><strong>Environment variables, Keychain credentials, and Tailscale mobile access</strong></summary>

### Environment Variables

`polyclaved` takes no CLI flags and is configured via environment variables (only one daemon may own a state directory at a time):

| Variable | Default | Purpose |
|---|---|---|
| `POLYCLAVE_STATE_DIR` | macOS: `~/Library/Application Support/polyclave`<br>Windows: `%LOCALAPPDATA%\polyclave` | State directory path |
| `POLYCLAVE_PORT` | `4310` | Loopback port (`0` picks an ephemeral free port; desktop shell always uses `4310`) |
| `POLYCLAVE_TAILSCALE_ORIGIN` | None | Optional `https://<host>` (e.g. `https://macmini.tailnet.ts.net`) so phone pairing QR codes point to Tailscale HTTPS |

### Keychain Credentials

1. **GitHub PR Gate (OS Keychain service `Polyclave.GitHub`)**:
   - `bot_token`: bot/author account used to push branches, open PRs, and enable/execute merges.
   - `reviewer_token`: distinct reviewer account used to submit independent PR reviews.
2. **Claude Worker (macOS Seatbelt)**: Claude Workers run in a Seatbelt sandbox that denies Keychain reads. Generate a long-lived token via `claude setup-token` and store it under service `Polyclave.Claude`, account `oauth_token` (or pass `CLAUDE_CODE_OAUTH_TOKEN` / `ANTHROPIC_API_KEY` in the daemon environment):
   ```sh
   security add-generic-password -s Polyclave.Claude -a oauth_token -w
   ```

### Mobile Access via Tailscale Serve

The daemon binds to `127.0.0.1` only. Phones connect through Tailscale Serve on the same host, which terminates TLS and injects the trusted `Tailscale-User-Login` header:

```sh
tailscale serve --bg 4310
```

Three server-side rules are enforced regardless of frontend code:
1. Any non-loopback `Host` request must carry a trusted identity header (`Tailscale-User-Login`) and a device token matching that identity.
2. Browser `Origin` is accepted only for the daemon's own loopback page, the Tauri shell, or — with a trusted identity header — the exact `https://<host>` target.
3. `POST /api/pairing/exchange` accepts only loopback `Host` or proxy-tagged requests and never reads an identity from the request body.

</details>

<details>
<summary><strong>Repository layout and state directory</strong></summary>

### Repository Layout

| Path | What it is |
|---|---|
| `bins/polyclaved` | Daemon: `127.0.0.1` HTTP/SSE API, host MCP server, Hub, PR Gate, Mesh routes |
| `crates/polyclave-proto` | Shared data types; exports `apps/polyclave-app/ui/src/generated/proto.ts` |
| `crates/polyclave-os` | Process supervision, file locks, and private file permissions on macOS & Windows |
| `crates/polyclave-store` | SQLite (WAL) store, FTS5 memory search, change log |
| `crates/polyclave-adapters` | Worker adapters for `codex`, `claude`, `agy`, `dsh`, and host MCP server |
| `crates/polyclave-core` | Git mirrors, Attempt worktrees, Run classification, turn runner, crash recovery |
| `crates/polyclave-hub` | Hub providers (API & CLI), Council, PR Gate, SCM observer, triage, memory & evolution |
| `crates/polyclave-mesh` | Deny-by-default cross-machine Mesh dispatch |
| `apps/polyclave-app/src-tauri` | Tauri v2 desktop shell (tray, keychain, daemon launcher) |
| `apps/polyclave-app/ui` | TypeScript frontend served from `ui/dist` by the daemon |

### State Directory

| Entry | Purpose |
|---|---|
| `polyclave.sqlite` | Single durable store: sessions, Runs, Attempts, turns, messages, memory, Hub ledger, pairing, Mesh |
| `host.lock` | OS file lock held while the daemon runs |
| `local-auth.token` | Local client key for this daemon instance (cleaned up on normal exit) |
| `mirrors/<hash>.git` | Host-owned bare mirror per repository (`receive.denyDeletes`, `receive.denyNonFastForwards`) |
| `staging/<runId>-a<n>.git` | Per-Attempt bare staging push target (never an R1 verification target) |
| `worktrees/<runId>-a<n>/` | Isolated per-Attempt working checkout |
| `isolated-homes/<vendor>/` | Isolated vendor homes linking only auth files and `skills`, preserving vendor history across Runs |
| `tmp/` | Per-turn MCP configs (`mcp-turn-<id>.json`) and release markers; cleaned on turn end/cancel/recovery |
| `hub-read-only/` | Scratch space for read-only Hub repository tools |
| `mesh-root.key` | Node Mesh signing root key |
| `empty-hooks/` | Empty hooks directory used when the host invokes Git |

</details>

<details>
<summary><strong>Run lifecycle and Attempt isolation</strong></summary>

A Run represents one coding task on one repository:

- `pending`: admitted, not started yet.
- `running`: an Attempt is active.
- `interrupted`: stopped and safe to retry (nothing pushed, or mirror unreadable).
- `needs_review`: host cannot decide automatically; awaits `accept` (confirming the SHA you saw), `fail`, or `allow_retry`.
- `done`: completed with a result from one of two sources: **host-verified** (`result_source = agent`: the agent's signed `submit_result` SHA matches the Attempt branch tip in the host mirror, the Run base is an ancestor, and every commit in the range carries a `Run-Id: <runId>` trailer) or **human `accept`** (`result_source = user`: manually confirmed by you after checking the SHA in `needs_review` or `interrupted`). `done` verifies branch integrity, not business correctness.
- `failed`: closed without a valid result.

Each Run advances through numbered Attempts (`agent/<runId>/a<n>`). On cancel or crash:
- If the host can prove the Worker can no longer write (Windows Job Objects, or Worker never started), the Attempt can resume in place;
- Otherwise (e.g., an already-running macOS Worker), the Attempt is marked `cancelled` or `superseded` and the next retry starts fresh at Attempt `n+1` from Run base.

Once `done`, the host fetches the verified SHA into `refs/heads/polyclave/<runId>`.

</details>

<details>
<summary><strong>Verification status (offline CI vs. real-environment acceptance)</strong></summary>

> "Offline" refers to automated tests using fake CLIs, fake HTTP servers, and local bare repos. See [HANDOFF.md](HANDOFF.md) for the latest run records.

| Capability | Offline Tests & CI | Real-Environment Acceptance |
|---|---|---|
| Worker Run (`codex`) | Adapter, handshake, staging import, R1 & recovery tests; macOS & Windows native CI | Verified with real `codex` Workers |
| Worker Run (`claude`) | Adapter & stream tests; refusal without confinement; macOS Seatbelt allows `CLAUDE_CODE_TMPDIR` private temp with `sandbox-exec` regression test | Verified on macOS with real `claude` Workers and `Bash` tool inside Seatbelt (`ls ~/.ssh` and loopback access denied); Windows has no Seatbelt confinement and refuses to start Claude Workers |
| `agy` / `dsh` Worker, Hub and PR Gate reviewer | Fake-script adapter, ACP bridge, provider and reviewer tests | `agy` ACP Worker was live-verified; `dsh` uses the user's login and configured models. Live results for every role are not established here |
| `polyclaved mcp-lead` | Stdio tools, setup and daemon HTTP dispatch tests | Connects a lead client to the local daemon using its token |
| CLI Hub (`codex`, `claude`) | Thread resume, delta continuation, dual-write tests | Verified in real CLI Hub runs |
| API Hub (DeepSeek) | Streaming, tool-call parsing & reasoning replay against fake endpoint | Live calls with `deepseek-flash` and `deepseek-v4-pro` |
| Desktop & Web UI | Offline Chrome checks at `1440×900` and `375×812` (only same-SHA CI turns test row green) | Real-device acceptance covers approval flows and settings |
| PR Gate & Cross-Review | Exact-SHA push, full-range review, `REVIEWER_SYSTEM_PROMPT` untrusted-data boundary, one-shot token helper & policy preflight tests | Live-verified: `single_account` merges (including `403` on free-plan private repos and preflight refusal on protected branches), `strict` second-account merge, and `local_only` gates; `designated_merger` verified with fakes (live hand-merge pending) |
| Phone Pairing & SCM Observer | QR roundtrip, same-origin `https://<host>` check, `source='host'` isolation for external reviews/comments | Verified on real Tailscale + GitHub repo |
| Mesh Dispatch | Daemon tests for `worker_run` / `run_status`, token scoping, session-scoped `request_id` idempotency & concurrency cap | Single-process loopback only; two-machine run pending |
| Local Memory | FTS5 search, candidate/verified states, 128-dim hashed byte-trigram vector fusion | No long-term real usage record yet |

</details>

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/privacy-scan.sh
```

UI checks (from `apps/polyclave-app/ui`):

```sh
npm run typecheck && npm run build && POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser
```

## Documents

| Topic | Path |
|---|---|
| v5 Design Spec | [2026-11-26-polyclave-v5-rust-design.md](docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md) |
| Work Plans | [phase1a](docs/superpowers/plans/2026-11-26-polyclave-v5-phase1a.md) · [phase1b](docs/superpowers/plans/2026-11-26-polyclave-v5-phase1b.md) · [stage2](docs/superpowers/plans/2026-11-27-polyclave-v5-stage2.md) · [stage3](docs/superpowers/plans/2026-11-27-polyclave-v5-stage3.md) |
| Collaboration & Handoff | [AGENTS.md](AGENTS.md) · [Design and review tradeoffs](scripts/lead/README.md#design-and-review-tradeoffs) · [REVIEWER.md](REVIEWER.md) · [HANDOFF.md](HANDOFF.md) · [PLAN-ISSUES.md](PLAN-ISSUES.md) |
| Product, Design & Lessons | [PRODUCT.md](PRODUCT.md) · [DESIGN.md](DESIGN.md) · [docs/LESSONS.md](docs/LESSONS.md) |

## License

[MIT](LICENSE)
