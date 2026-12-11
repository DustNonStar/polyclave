# Batch 8→9 Audit — slice-6-ui-tauri

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / n/a`
- **Network Access Observed**: `no`

## Executive Summary
- **There are two P1s. Both sit in lifecycle paths, not in rendering.**
  - **F1, daemon stderr.** The Tauri shell starts `polyclaved` with stderr on a pipe it never reads (`shell.rs:81-86,102-108`).
    - While the desktop runs, the daemon blocks as soon as that pipe is full.
    - **Quit desktop** leaves the daemon running by design. After that, every `eprintln!` hits a broken pipe and panics the task that logged. One example is the SCM observer loop (`scm_observer.rs:464,709-727`).
    - The CLI start path already sends daemon output to `daemon.log` (`daemon.rs:104-160`).
  - **F2, PR gates cannot be ended.** No UI action, HTTP route or MCP tool can move a non-terminal PR gate to a terminal state, and `delete_project` refuses any gate outside `merged/escalated/failed` (`project_delete.rs:25`).
    - So Settings → Projects → Delete dead-ends for any project with a paused, scope-violation or awaiting-* gate.
    - The UI's only ways out are to re-run the gate or to Approve it, which merges the PR.
- **Renderer security holds. The Tauri surface is loose but not exploitable today.**
  - `ui/src` has no HTML sink. Every untrusted string (Worker reports, diffs, PR comments, Hub and host text) goes through `textContent`.
  - Links must be http(s) and carry `noopener noreferrer`. PR links must be https. Worker claims are labelled as claims. No §1.3 invariant is violated.
  - Hardening items are P2 (F12, F13):
    - the full bearer goes to any webview script through the unscoped `local_connection` command plus `withGlobalTauri`;
    - there is no navigation or new-window policy;
    - the CSP keeps `style-src 'unsafe-inline'`.
- **One render model causes most of the P2s: every `change` event triggers a full snapshot fetch and a full DOM rebuild.**
  - Consequences:
    - typed text is lost (F3; PLAN-ISSUES.md:1225 confirmed, plus three more fields);
    - the inspector renders race each other (F7);
    - it is the mechanism behind the `hub-hygiene.mjs:121` flake (F19);
    - each event costs about 19 requests, including endpoints for paused features (F11).
  - Two motion loops also bypass FrameClock's 0 fps sleep (DESIGN.md:626):
    - the Topology `ResizeObserver` re-arms itself on every callback (F4);
    - Pet Stage runs its own requestAnimationFrame loop (F5).
- **E18 (automated 1440/375 sign-off) is not met today.**
  - Browser CI runs only Chromium against route mocks. It never exercises WKWebView (the macOS Tauri engine), the Tauri bridge or a real daemon.
  - Every UI job in HANDOFF 8.2–8.3 still needed a hand check by the merge reviewer. `handcheck/` holds 79 tracked files, about 4.8 MB.
  - F18 proposes one CI job against a real daemon, in Chromium and WebKit, to replace the per-job hand checks. Workers cannot run any UI check in their sandbox today (F20).
- **About 0.75k lines of TypeScript plus about 124 i18n lines of paused-feature UI can be cut** (F5, F27).
  - Six more cut candidates sit outside the paused list (anti-anchoring), F21–F26:
    - a dead `Auto` toggle;
    - a duplicate model pill;
    - a 46-line status switch;
    - state preservation that only runs on a language switch;
    - fallbacks for older daemons;
    - 6 dead i18n keys plus 3 stale CSS selectors.
  - The fix for F1 also removes the second, desktop-only copy of the daemon start logic.

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | needs-host-verification | novel | `apps/polyclave-app/src-tauri/src/shell.rs:81-86` | Desktop-spawned daemon writes stderr into a pipe nobody reads: it blocks when full, and `eprintln!` panics after Quit desktop |
| F2 | P1 | static-inference | known | `apps/polyclave-app/ui/src/views/inspector.ts:490-540` | No UI action, route or MCP tool ends a non-terminal PR gate, so project deletion dead-ends with 409 `project_live_work` |
| F3 | P2 | test-evidenced | known | `apps/polyclave-app/ui/src/state/focus.ts:1-14` | Every live re-render wipes typed text in the decision note, Worker chat, council note and Files path |
| F4 | P2 | needs-host-verification | novel | `apps/polyclave-app/ui/src/views/inspector.ts:207-208` | Topology `ResizeObserver` re-arms inside its own callback, giving a relayout every frame |
| F5 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/motion/pet-stage.ts:158-174` | Pet Stage runs a private requestAnimationFrame loop that ignores the FrameClock 0 fps sleep |
| F6 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/app.ts:253-260` | Resync, reconnect and auth recovery clear live turns without sending `pc-idle`, so motion stays in "running" |
| F7 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/views/inspector.ts:95-109` | Async inspector renders can finish out of order, so a single-click decision can hit a stale Run |
| F8 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/styles/chat.css:158` | Host notices, including turn failures, are cut to one ellipsized line that cannot be expanded |
| F9 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/styles/base.css:11-16` | `user-select:none` on body plus a stale allowlist: SHAs, run ids, errors and the file viewer cannot be copied |
| F10 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/app.ts:461` | `pagehide` aborts the event stream permanently, so a page restored from bfcache stays frozen |
| F11 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/app.ts:205-249` | Each `change` causes about 19 snapshot requests (paused features included) and a full DOM rebuild |
| F12 | P2 | needs-host-verification | known | `apps/polyclave-app/src-tauri/tauri.conf.json:8-11` | Unscoped IPC gives the full bearer to any webview script; `style-src 'unsafe-inline'` is probably unneeded |
| F13 | P2 | needs-host-verification | novel | `apps/polyclave-app/ui/src/views/elements.ts:85-104` | No navigation or new-window policy: in the Tauri window, external `_blank` links behave differently per engine |
| F14 | P2 | static-inference | known | `apps/polyclave-app/src-tauri/build.rs:5-12` | build.rs silently embeds the placeholder shell or a stale `ui/dist`, and writes icons into the source tree |
| F15 | P2 | static-inference | novel | `DESIGN.md:15` | DESIGN.md drift: CUA Reclaim not built, paused features described as shipped, archived system first, wrong claims |
| F16 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/views/flows.ts:216,224` | UI hard-codes model policy (reviewer model, DeepSeek order, 512K window) and server strings |
| F17 | P2 | static-inference | novel | `apps/polyclave-app/ui/src/views/sidebar.ts:23-24` | Sidebar and status-bar counts include hidden projects; Needs-you excludes them (DESIGN.md:656) |
| F18 | P2 | test-evidenced | known | `.github/workflows/check.yml` | E18 unmet: browser CI is Chromium-only and mocked; WKWebView, the Tauri bridge and a real daemon are never tested |
| F19 | P2 | needs-host-verification | known | `apps/polyclave-app/ui/tests/hub-hygiene.mjs:121` | Flake mechanism: the click races a reconnect-driven full re-render of the queued tray, with no retry |
| F20 | P2 | test-evidenced | known | `apps/polyclave-app/ui/package.json` | UI sandbox gap: no `node_modules`, `dist` or browsers, so Workers cannot typecheck or run UI tests |
| F21 | Cut | static-inference | novel | `apps/polyclave-app/ui/index.html:96` | The `Auto` toggle is visible and toggles, but nothing reads it |
| F22 | Cut | static-inference | novel | `apps/polyclave-app/ui/index.html:95` | The composer model pill duplicates the header model selector |
| F23 | Cut | static-inference | novel | `apps/polyclave-app/ui/src/views/inspector.ts:19-64` | The 46-line `displayStatus` switch could be a key lookup |
| F24 | Cut | static-inference | novel | `apps/polyclave-app/ui/src/views/settings.ts:505-514` | Form-state preservation runs only when the language changes while Settings is open |
| F25 | Cut | static-inference | novel | `apps/polyclave-app/ui/src/api/client.ts:20-28` | Field-by-field fallbacks for older daemons, plus a provider kind with no backend |
| F26 | Cut | static-inference | novel | `apps/polyclave-app/ui/src/i18n.ts` | 6 dead i18n keys and 3 stale CSS selectors |
| F27 | Cut | static-inference | known | `apps/polyclave-app/ui/src/views/settings.ts:158-296` | UI for paused features: Council, Mesh, Evolution/Skills, Community (ntfy is a candidate; Pet Stage is F5) |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**:
  - **F1:** start the desktop daemon through the CLI `start_on_demand` path, so output goes to `daemon.log`.
  - **F2:** add a gate close/abandon transition plus a button, and name the blocking gate in the delete 409.
- **Fold into Batch 9 design**:
  - Design items:
    - F11: topic-scoped sync and paused endpoints dropped.
    - F16: a host-owned model table (reviewer default, display order, context window) and generated evidence constants.
    - F15: generate the remaining DTOs from `polyclave-proto` and split DESIGN.md.
    - F18: a real-daemon Chromium + WebKit 1440/375 CI job that replaces per-job hand checks.
    - F20: UI toolchain in the Worker sandbox, or host-side UI checks in the job-branch gate.
    - F12, F13, F14: shell capabilities, navigation policy and build hygiene, done while `shell.rs` is open for F1.
  - Small ride-along fixes (≤ 10 LOC each, any UI job): F3, F4, F6, F7, F8, F9, F10, F17, F19.
- **Cut / Simplify**: F5, F21, F22, F23, F25, F26, F27 (about −1.3k LOC including i18n lines); F1 also removes the desktop/CLI duplicate spawn.
- **Defer**:
  - F24, which is low value either way.
  - F12's `style-src` tightening, until F18 exists to catch layout regressions.

## Callers
- **Coverage Declaration**:
  - Full read:
    - `apps/polyclave-app/ui/src/**`: 38 files, 29 `.ts` (including `generated/proto.ts` and `vendor/qrcode-generator.d.ts`) and 9 `.css`.
    - `apps/polyclave-app/ui/index.html`, `apps/polyclave-app/ui/build.mjs`, `apps/polyclave-app/ui-shell/index.html`.
    - `apps/polyclave-app/src-tauri/{Cargo.toml,build.rs,tauri.conf.json,src/main.rs,src/lib.rs,src/shell.rs,src/keyring.rs}`.
    - `DESIGN.md`.
  - Grep-only:
    - `apps/polyclave-app/ui/tests/*.mjs` (26 files, 4,043 lines);
    - `handcheck/` (file listing only);
    - `.github/workflows/check.yml`.
  - Targeted cross-file lookups, used only to verify Slice 6 findings:
    - `bins/polyclaved/src/auth.rs:48-60`
    - `bins/polyclaved/src/routes.rs:74-117,600-660`
    - `bins/polyclaved/src/hub_api/http.rs:122-233,368-370,1954-2000`
    - `bins/polyclaved/src/daemon.rs:96-160,213-240`
    - `bins/polyclaved/src/main.rs:32-76,195-235`
    - `crates/polyclave-store/src/project_delete.rs:21-39`
    - `crates/polyclave-hub/src/scm_observer.rs:57,440-470,709-727`
    - `crates/polyclave-hub/src/cli_provider.rs:118-131,210-224`
    - `crates/polyclave-core/src/classify.rs:69`
    - `crates/polyclave-os/src/unix.rs:91-95`
    - `api_provider.rs:41-46,60`
    - `PLAN-ISSUES.md:1013,1205-1229,1361-1367`
    - `HANDOFF.md` 8.2–8.4c (`:1122-1520`)
    - spec `:43-44,179-193,264-280`
    - fact-pack §§1–10
  - Not touched: everything else in the repo, including `ui/package-lock.json` and the other slices' scopes.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  1. **Bootstrap** (`api/sse.ts` `bootstrap()`):
     - The Tauri path calls `local_connection` and requires the origin to be pinned to `127.0.0.1:4310`.
     - `#pair=` works only on https. It exchanges the pairing secret for a device token stored in `localStorage['pc-device']`.
     - `#token=` works only on loopback http and stores the token in `sessionStorage['pc-session']`.
     - `replaceState` strips the hash. `trustedOrigin` accepts loopback http or same-origin https.
  2. **Transport** (`api/sse.ts`):
     - `request()` uses `redirect:'error'` and `cache:'no-store'`, so no bearer follows a redirect. A 401 raises `Unauthorized`, which leads to `recoverAuth`.
     - `follow()` is the SSE parser. It caps the buffer at 1 MiB and 256 lines, backs off from 150 ms to 2.5 s, and emits a synthetic `resync_required` after each reconnect.
  3. **Daemon side of the same boundary** (lookup only):
     - The origin allowlist includes `tauri://localhost` and `http://tauri.localhost` (`auth.rs:48-60`).
     - The browser UI is served with the same CSP except `connect-src 'self'` (`routes.rs:74-117`).
     - The SSE stream sends `resync_required` with `{}` and then ends (`routes.rs:600-660`).
  4. **Tauri IPC**:
     - Commands: `local_connection`, `key_status`, `save_key` and `delete_key`. There is no capabilities directory and no app ACL manifest.
     - Tray menu items `open` and `quit` (`app.exit(0)`). `RunEvent::Reopen` and `CloseRequested` both hide the window.
     - An attention notifier thread polls `/api/attention` every 3 s via `get_if_running`, which never spawns the daemon. It de-duplicates by `(topic,id)`.
  5. **Daemon lifecycle seam.** `Daemon::connect` (`shell.rs:56-136`) spawns the companion, waits up to 6 s for readiness, and probes the token file with symlink, size and hex checks. The CLI has its own `start_on_demand` (`daemon.rs:104-160`) — two divergent implementations (F1).
  6. **Mutating UI actions**:
     - Run decisions: Accept with `seen_sha` (two-step), confirm failed and allow retry (one click, note required).
     - PR gates: approve (sends the displayed `head_sha`) and run the gate again.
     - Tickets: create and close. Worker: dispatch.
     - Projects: register, hide and delete.
     - Devices: pair and revoke.
     - Settings: role presets, review policy, repo merge settings.
     - Memory: confirm and archive.
     - Global pause and resume, queued-message withdraw, Hub turn cancel (`chat.ts:108`, `app.ts:372`), Run cancel (`inspector.ts:666`).
     - There is no PR-gate close (F2).

## Safety constraints
- **Non-Cuttable Invariants Audit**: none of the six §1.3 invariants is violated in this slice, and none of the cuts F21–F27 touches them.
  1. *R1/R3 and Attempt isolation.*
     - The UI never sets `done`. Accept posts the `seen_sha` of the displayed result, and the server re-validates it.
     - `evidence.ts` renders Worker statements as claims and keeps them apart from host-observed facts.
  2. *Git safety.*
     - Gate approval sends the exact `head_sha` on screen (`inspector.ts:526`). There is no force-push or history-rewrite control anywhere in the UI.
  3. *Sandbox and credential isolation.*
     - Keyring writes are keyed through the daemon's `credential-binding`. The namespaced service is `Polyclave.Provider.<sha256(id\0base)>` (`api_provider.rs:41-46`), and profile ids are validated as `[A-Za-z0-9_-]{1,100}` (`keyring.rs`).
     - A secret is never returned to the webview; only a masked tail is.
  4. *Five auth surfaces* (only the Tauri one is in scope):
     - IPC, CSP and keyring are covered in F12 and F13.
     - `connect-src` admits only IPC and `http://127.0.0.1:4310`, which is right for both WebView origins.
     - Tokens are held in memory, in sessionStorage on loopback http, or in localStorage (device token, https only), and the URL hash is scrubbed. No bypass was found.
  5. *Untrusted data and injection boundary.*
     - `ui/src` has zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/`document.write`. `h()` writes `textContent`, and unknown keys become properties.
     - `richText` builds DOM nodes. Only `http(s):` URLs become links (`elements.ts:85-104`); anything else stays literal text.
     - PR links must be https (`safeHttpsUrl`, `inspector.ts:391-399`). `markdown-safety.mjs` covers this.
     - Host and agent messages render with distinct styles.
  6. *Private files and privacy.*
     - The shell reads `local-auth.token` with symlink, size and hex checks. The UI makes no external requests, enforced by the CSP and by the abort guard in `offline-browser.mjs`.
     - The F1 fix must keep `daemon.log` at 0600, as `daemon.rs:140-144` does.
- **Verification of Plan's "To-Verify" Claims**:

| Claim | Verdict | Evidence |
|---|---|---|
| Decision note is lost when the Review panel re-renders (PLAN-ISSUES.md:1225) | confirmed | `inspector.ts:632-633` + `focus.ts:1-14` (value not restored); the test works around it in `hub-hygiene.mjs:91-108`; same mechanism at `inspector.ts:361-362,690-691,705-726` (F3) |
| `ui/tests/hub-hygiene.mjs:121` is flaky | partial | mechanism found statically: `sse.ts:98-101,137-139` + `app.ts:253-260` + `chat.ts:308-330`, and `:121` has no retry; not reproduced, since this sandbox has no browser runtime (F19) |
| UI sandbox lacks `node_modules` | confirmed | no `ui/node_modules`, `ui/dist` or Playwright cache; `build.mjs` copies `qrcode-generator` from `node_modules`; headless Chrome cannot create a profile here (F20) |
| `withGlobalTauri` / CSP `connect-src` / `style-src` | confirmed present, low risk | `tauri.conf.json:8,11`; `connect-src` is correctly narrow; `style-src 'unsafe-inline'` is likely unneeded (F12) |
| `build.rs` silently swaps `frontendDist` | confirmed | `build.rs:5-12` against `tauri.conf.json:6` (F14) |
| `pr_gates` has no cancel/reject, which blocks `delete_project` (D5 lead) | confirmed (UI and API side) | `project_delete.rs:25`; routes cover only list/get/approve/diff/run; MCP tools cover only open/get/run/approve/diff; UI actions at `inspector.ts:490-540` (F2) |
| E18: 1440/375 UI acceptance without a manual merge reviewer | refuted (not automated yet) | `check.yml` runs Chromium only against route mocks; HANDOFF 8.2 A, 8.2 B and 8.3 each record hand checks (F18) |
| Spec decision 49: project delete UX (spec `:271-280`) | confirmed, matches spec | `settings.ts:463-503` shows name, path and warning and needs a second click; the 409 message appears in the dialog (`project-delete.mjs:25`) |
| Spec decision 48: reviewer sender toggle | confirmed implemented | `app.ts:342-350`, `chat.ts:177-180`; minor: the toggle also shows on the phone layout, where the server refuses it |
| DESIGN.md "zero backdrop-filter" and columns 276/432 px with a 34 px status bar | confirmed | `styles/tokens.css`; grep for `backdrop-filter` finds nothing |

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**: module budget below.
  - *Switches* counts env vars, storage keys, URL-hash parameters and media/setting toggles the module reads.
  - *Tests* lists test files that reference the module's DOM or behaviour, by filename and grep; this is not coverage instrumentation.
  - *Real-device verified* comes from HANDOFF 8.2–8.4c.

| Module | LOC | pub fn / exports | Error variants | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| `ui/src/app.ts` | 461 | 0 (entry) | 0 (consumes `Unauthorized`) | 5 | most browser tests (mocked) | manual 1440/375 hand checks only (8.2 A/B, 8.3) |
| `ui/src/api/client.ts` | 133 | 13 | 0 | 0 | indirect via route mocks | no |
| `ui/src/api/sse.ts` | 141 | 9 | 1 (`Unauthorized`) | 5 (`#token=`, `#pair=`, `pc-session`, `pc-device`, Tauri path) | `restart-reconnect`, `pairing-flow`; none for server `resync_required` or the Tauri branch | Tauri branch: no record |
| `ui/src/generated/proto.ts` | 162 | 79 | 0 | 0 | CI proto sync check | n/a |
| `ui/src/i18n.ts` | 1423 | 7 | 0 | 2 | `i18n-zh-cn` | n/a |
| `ui/src/state/store.ts` | 157 | 24 | 0 | 0 | `attention-count`, `hidden-projects`, `needs-you-approval-first` | n/a |
| `ui/src/state/focus.ts` | 14 | 1 | 0 | 0 | none (worked around in `hub-hygiene`) | no |
| `ui/src/views/inspector.ts` | 755 | 3 | 0 | 0 | `approval-card`, `pr-gate-approval`, `pr-gate-rerun`, `legacy-gate-approval`, `review-off-approval`, `hub-hygiene`; none for Worker chat or Files | manual (`handcheck/approval-card-evidence`) |
| `ui/src/views/chat.ts` | 452 | 3 | 0 | 0 | `chat-layout`, `chat-ordering`, `chat-session-filter`, `turn-liveness`, `reviewer-sender` | manual (8.2 B) |
| `ui/src/views/settings.ts` | 577 | 1 | 0 | 3 | `repo-scm-settings`, `role-presets-review-modes`, `project-delete`, `pairing-flow`, `offline-browser` | manual; UI deletion hand check still pending in 8.3 |
| `ui/src/views/flows.ts` | 304 | 7 | 0 | 1 | `pr-gate-defaults`, `ticket-close` | no |
| `ui/src/views/elements.ts` | 194 | 11 | 0 | 0 | `markdown-safety` | n/a |
| `ui/src/views/evidence.ts` | 192 | 5 | 0 | 0 | `approval-card` | manual |
| `ui/src/views/model-select.ts` | 117 | 6 | 0 | 0 | `offline-browser` | no |
| `ui/src/views/sidebar.ts` | 82 | 2 | 0 | 2 | `sidebar-cleanup`, `hidden-projects` | manual |
| `ui/src/views/statusbar.ts` | 74 | 3 | 0 | 0 | `offline-browser` (overflow only) | manual |
| `ui/src/views/{dialog,qr,icons}.ts` | 165 | 12 | 0 | 0 | `qr-roundtrip`; the others only indirectly | QR pairing: manual |
| `ui/src/motion/*` (8 files, excluding pet) | 376 | 16 | 0 | 3 | `offline-browser` (`data-motion` attribute only) | no |
| `ui/src/motion/pet-stage.ts` | 437 | 3 | 0 | 0 | `offline-browser` (canvas non-empty) | no |
| `ui/src/styles/*.css` (9 files) | 1038 | n/a | n/a | 1 breakpoint (859 px) | `offline-browser` overflow at 1440 and 375 (Chromium) | manual |
| `src-tauri/src/shell.rs` | 320 | 1 command + `Daemon::{get,get_if_running}` | `String` only | 1 env (`POLYCLAVE_STATE_DIR`) | 0 | no record in 8.2–8.4c |
| `src-tauri/src/keyring.rs` | 178 (45 test) | 3 commands | `String` only | 0 | 2 unit tests | no record |
| `src-tauri/build.rs` | 71 | n/a | n/a | 1 (`TAURI_CONFIG`) | 0 | no |
| `src-tauri/src/{main,lib}.rs` | ~25 | n/a | n/a | 0 | 0 | n/a |

- **Intervention evidence**:
  - The three UI-touching jobs in HANDOFF 8.2–8.4c, 8.2 A (`:1122-1185`), 8.2 B (`:1186-1339`) and 8.3 (`:1340-1388`), each needed a manual 1440/375 hand check by the merge reviewer.
  - In 8.2 B the hand check found that the reviewer toggle overflowed at 375 px with macOS fonts, which the mocked CI did not catch.
  - In 8.3 the hand check for deleting projects through the UI was still pending.
  - 8.4a–8.4c are CLI-only. Baseline: 1 manual UI intervention per UI job.
  - `handcheck/` holds 79 tracked files, about 4.8 MB, mostly JPEG screenshots kept in git.
- **Hot-path frequencies (static)**:
  - `sync()` runs about 19 requests per debounced `change`, with a 60 ms debounce and no in-flight guard.
  - The Topology `ResizeObserver` fires once per frame while visible (F4). Pet Stage runs at about 30 fps, or about 70 fps while moving (F5).
  - `chat.ts` keeps a 1 s interval timer on all the time.
  - The tray polls attention every 3 s. With the mocked SSE, the client reconnects up to every 2.5 s.

## Findings
### F1 [P1] [needs-host-verification] [novel] Desktop-spawned daemon writes stderr into a pipe nobody reads
- **Location**:
  - `apps/polyclave-app/src-tauri/src/shell.rs:81-86` (`Daemon::connect`: `.stdout(Stdio::null()).stderr(Stdio::piped())`).
  - `:102-108` and `:127-131`: the `Child`, which still owns its `ChildStderr`, moves into a thread that only calls `c.wait()`.
- **Problem / Drift / Redundancy**:
  - **How the pipe arises.** When nothing listens on 4310, the shell runs the companion `polyclaved` with no arguments, which serves in the foreground (`bins/polyclaved/src/main.rs:62-64`).
    - Only the early-exit path reads the pipe, and only 1 KiB (`:112-123`).
    - `Child::wait()` drops only stdin. So for the daemon's whole life the read end stays open in the shell and is never drained.
  - **While the desktop runs:** once the OS pipe buffer fills, the next `eprintln!` blocks. The global stderr lock then stalls every other thread that logs.
    - Server paths log through `eprintln!` in many places, e.g. `scm_observer.rs:464` (auto-merge failure), `pr_gate.rs:1386-1479` (scratch sweeps), `branch_cleanup.rs`, `runs.rs` cache sweeps and `hub_api.rs`.
    - `cli_provider.rs:218` logs on every Claude Hub turn when `POLYCLAVE_CLAUDE_HUB_MAX_TURNS` is invalid.
  - **After Quit desktop** (`shell.rs:247,258` → `app.exit(0)`):
    - The daemon keeps running by design: "The local daemon remains running when this window closes" (`ui-shell/index.html`; spec decision 3). Its fd 2 is now a pipe with no reader.
    - Rust ignores SIGPIPE, so the write returns `EPIPE` and `eprintln!` panics. The repo already records this hazard at `crates/polyclave-os/src/unix.rs:92-93` ("`eprintln!` panics when stderr is broken").
    - The task that logged dies. For example, an auto-merge failure log inside `ScmObserver::poll_once` ends the observer task spawned at `scm_observer.rs:709-727`. GitHub-backed gates then stop advancing, with no visible error, until the daemon restarts. A panic while holding a `std::sync::Mutex` would also poison it.
  - **The same thing is already solved on the CLI side.** `start_on_demand` (`bins/polyclaved/src/daemon.rs:104-160`) checks the host lock, sends stdout and stderr to a private `daemon.log`, calls `process_group(0)` and removes `POLYCLAVE_TOKEN`/`POLYCLAVE_PRINT_TOKEN` from the environment.
  - The desktop spawn duplicates that logic and has drifted from it. It is also the plan's "desktop vs CLI duplicate implementation" item.
  - On Windows (`CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`) the daemon also outlives the shell, so the same failure applies there.
- **Action & Blast Radius**:
  - Expose `start_on_demand` as a `polyclaved start` subcommand and have `shell.rs` run it, then only probe and connect. For the early-exit message, read the tail of `daemon.log`.
  - Interim one-line fix: open `<state>/daemon.log` (append, 0600) and pass it as stdout and stderr instead of `Stdio::piped()`.
  - Optional: a non-panicking log helper (`let _ = writeln!(io::stderr(), …)`, as `unix.rs:91-95` already does) for long-lived server tasks.
  - LOC: about −45/+15 in `shell.rs` and about +15 in `daemon.rs`/`main.rs`. Blast radius: the desktop spawn path only, with no API change.
- **Host Verification Command**: on macOS.
  1. Stop any daemon, build, and launch the desktop binary from `target/debug/` with its companion next to it, inheriting an invalid env value:
     `polyclaved stop; cargo build -p polyclaved -p polyclave-app && (POLYCLAVE_CLAUDE_HUB_MAX_TURNS=x ./target/debug/polyclave-app &) ; sleep 8; lsof -a -p "$(pgrep -x polyclaved)" -d 2`
     - Expected today: `PIPE`. Expected after the fix: a regular `daemon.log`.
  2. Click **Quit desktop** in the tray and run the `lsof` command again. It should still show `PIPE`, now with no reader.
  3. Start a Hub turn on a Claude-CLI profile from the browser UI. The bug shows as the turn never starting, because its task panics at `cli_provider.rs:218`.

### F2 [P1] [static-inference] [known] No action ends a non-terminal PR gate, so project deletion dead-ends
- **Location**:
  - `apps/polyclave-app/ui/src/views/inspector.ts:490-495` (`canRunGate`), `:512` (an `awaiting_merger` hint only), `:517-535` (Approve only).
  - `apps/polyclave-app/ui/src/api/client.ts`: no gate cancel or close call.
  - Cross-checked: `crates/polyclave-store/src/project_delete.rs:25` and `bins/polyclaved/src/hub_api/http.rs:368-370`.
- **Problem / Drift / Redundancy**:
  - `live_work` refuses deletion while any gate of the repo is outside `merged`/`escalated`/`failed`, and returns 409 `project_live_work`. The delete dialog shows that message (`settings.ts:463-503`), but no screen can move a gate into an allowed state. What the gate card offers, by status:
    - `paused` and `scope_violation`: only **Run PR gate** again, which continues the pipeline.
    - `awaiting_human_approval`: only **Approve**, which merges on GitHub-backed gates.
    - `awaiting_merger`, `revise_requested`, `awaiting_checks` and `approved`: nothing.
  - The routes (`/pr-gates`, `/{id}`, `/{id}/approve`, `/{id}/diff`, `/{id}/run`) and the MCP tools (`open/get/run/approve_pr_gate`, `pr_gate_diff`) have no cancel, reject or close either.
  - The other live-work kinds can all be ended from the UI: Runs can be cancelled (`inspector.ts:666`), Hub turns stopped (`chat.ts:108`), and councils decided.
  - Today's workarounds:
    - approve, merging code the author wants to abandon;
    - close the PR on GitHub and hope the observer fails the gate (unverified);
    - edit SQLite by hand.
  - This breaks D3 "delete a project without the author's shell". Superseded gates also only stop counting in the badge (DESIGN.md:656); they never end.
- **Action & Blast Radius**:
  - Add one terminal transition, `POST /api/pr-gates/{id}/close {reason}` → `failed`, with the reason recorded. Expose the same transition as a Lead MCP tool.
  - Add a danger button with a required note on the gate card for every non-terminal status.
  - Make the delete 409 name the blocking gate and link to it.
  - About +60 LOC across store, route, tool and UI, of which the UI part is about 15, plus 1 browser test. The state machine belongs to Slices 2 and 5a.

### F3 [P2] [test-evidenced] [known] Typed text in the inspector is wiped on every live re-render
- **Location**:
  - `apps/polyclave-app/ui/src/state/focus.ts:1-14`: `withFocusPreserved` restores focus and selection, but not `.value`.
  - `views/inspector.ts:632-633` (decision note), `:690-691` (Worker chat), `:361-362` (council note), `:705-726` (Files path input).
- **Problem / Drift / Redundancy**:
  - Each `change` event triggers `sync()` and then `act.rerender()`, which rebuilds the inspector. The new textarea gets the same `data-focus-key`, and focus and caret come back, but the typed text is gone.
  - The note is required for Mark failed and Allow retry, so on a busy board the user may have to type it several times.
  - Evidence: `ui/tests/hub-hygiene.mjs:91-108` says "a click can land on a node that is replaced before it fires". It retries up to 4 times and re-fills the note on each attempt.
  - Drift: the field-preservation rule lives only in the archived part of DESIGN.md (`:480`, "never disturbed by a live update"). The v5 section (`:574-635`) never restated it.
- **Action & Blast Radius**:
  - Keep a module-level `drafts` map keyed by focus key. Write it on `input`, apply it when the field is created, and clear it on submit. Alternatively, have `withFocusPreserved` copy `.value` across for each keyed input.
  - About +10 LOC. After the fix, remove the retry loop in `hub-hygiene.mjs` (about −12 LOC).

### F4 [P2] [needs-host-verification] [novel] Topology ResizeObserver re-arms itself, giving a relayout every frame
- **Location**: `apps/polyclave-app/ui/src/views/inspector.ts:203-208` (`layoutTopology`)
- **Problem / Drift / Redundancy**:
  - The observer's callback is `layoutTopology` itself, and every call does `observer.disconnect(); observer.observe(parent)`.
  - Under the ResizeObserver spec, a fresh observation of an element with non-zero size is always active. At the same depth it is skipped this frame, raising "loop completed with undelivered notifications", and delivered on the next frame, where it re-arms again.
  - Expected effect while Topology is visible (the default desktop subtab), on every frame:
    - `#topo-wires` is cleared and rebuilt (`:219-240`);
    - every node's style is rewritten;
    - `topo.style.height` is reset.
  - That is a permanent 60 fps layout loop outside FrameClock, against DESIGN.md:626, and costly on battery.
  - CI likely misses it. Topology is rendered in `offline-browser.mjs` and `hidden-projects.mjs`, which collect only Playwright `pageerror` (`offline-browser.mjs:103`), and Chromium is not known to report RO loop errors there. The host check below settles it.
- **Action & Blast Radius**:
  - Create the observer once. Re-observe only when the target element changes, by storing the last target and calling disconnect/observe only on a change.
  - About +3/−1 LOC. No other callers.
- **Host Verification Command**: In the desktop UI with Topology visible, run in the DevTools console:
  `let n=0;new MutationObserver(m=>n+=m.length).observe(document.getElementById('topo-wires'),{childList:true});setTimeout(()=>console.log('wire mutations in 2s:',n),2000)`
  - Expected today: well above 0 while idle. Expected after the fix: 0.

### F5 [P2] [static-inference] [novel] Pet Stage runs a private requestAnimationFrame loop that ignores FrameClock
- **Location**: `apps/polyclave-app/ui/src/motion/pet-stage.ts:153-174`
  - `tick` re-schedules itself unconditionally at `:174`.
  - The interval is 14 ms while dragging or moving and 32 ms otherwise (`:169`).
- **Problem / Drift / Redundancy**:
  - The stage drives its own `requestAnimationFrame` chain, including idle "ambient life". It stops only when the stage is disabled or hidden.
  - This breaks DESIGN.md:626 ("One FrameClock drives everything … sleep to 0fps 1.2 s after idle"). `data-motion="0fps"` can be set while the canvas keeps redrawing at about 30 fps.
  - The test asserts only the attribute and a non-empty canvas (`offline-browser.mjs`).
- **Action & Blast Radius**:
  - Cut it, since Pet Stage is a paused feature. Remove:
    - `motion/pet-stage.ts` (437 LOC);
    - the `#pet-stage` canvas (`ui/index.html:79`);
    - the pet rules in `styles/composer.css`;
    - 4 i18n keys in both languages;
    - the pet assertion in `offline-browser.mjs`.
  - Net about −470 LOC. If it is ever kept, subscribe it to `FrameClock` instead.

### F6 [P2] [static-inference] [novel] Motion stays "running" after a resync, reconnect or auth recovery
- **Location**:
  - `apps/polyclave-app/ui/src/app.ts:253-260` (resync), `:417` (`recoverAuth`), `:437` (`startFollow`).
  - Idle is dispatched only at `:241` and `:285`.
- **Problem / Drift / Redundancy**:
  - All three paths call `S.live.clear()` but never send `pc-idle`. `pc-idle` fires only on a `finished` agent frame (`:285`), or inside `sync()` when the reviewing state flips from true to false (`:241`).
  - If a turn's `finished` frame is lost across a reconnect (daemon restart, laptop sleep, SSE drop), FrameClock stays in `running` or `thinking`.
  - The aurora shader and composer prism then keep animating until some unrelated turn finishes, and the UI suggests work is in progress when none is.
- **Action & Blast Radius**: Add one helper that sends `reviewing ? 'pc-review' : 'pc-idle'` whenever live turns are cleared, and call it from the three paths. About +4 LOC.

### F7 [P2] [static-inference] [novel] Async inspector renders can finish out of order
- **Location**: `apps/polyclave-app/ui/src/views/inspector.ts:95-109` (`renderInspector`), `:588-591` (`review()` awaits `api.run(id)`)
- **Problem / Drift / Redundancy**:
  - Every render of the Review panel awaits a fresh `api.run(S.activeRun)`. The only staleness guard is `S.panel !== which`; there is no render sequence and no run-id check.
  - With frequent `change` events, or a user clicking between Runs, a slow response for Run A can land after Run B's and overwrite the panel while `S.activeRun` is B.
  - Accept is protected by its two-step confirm. Mark failed and Allow retry are single clicks, so their decision goes to the stale Run on screen, not the one the sidebar shows as selected.
- **Action & Blast Radius**: Take `const seq = ++renderSeq` on entry, and bail after each await if `seq !== renderSeq` or `r.id !== S.activeRun`. About +4 LOC. F11's reduced fetching would remove the per-render `api.run`.

### F8 [P2] [static-inference] [novel] Host notices are clipped to one line and cannot be read in full
- **Location**: `apps/polyclave-app/ui/src/styles/chat.css:158` (`.msg--host .msg-body {overflow:hidden; text-overflow:ellipsis; white-space:nowrap}`), `views/chat.ts:197`
- **Problem / Drift / Redundancy**:
  - Host notices carry operational errors, for example "Hub turn failed: {error}." (`bins/polyclaved/src/hub_api.rs:3893`) and PR-gate escalations.
  - They render as one ellipsized line with no `title`, no expand control and no copy path (F9). At 375 px most of the error is invisible, which works against D3 error visibility.
  - Spec decision 48 and PLAN-ISSUES.md:1205 asked for quiet notices, not truncated ones.
- **Action & Blast Radius**: Keep the one-line look but make each notice expandable on click, toggling `white-space:normal`, and set `title`. About +6 LOC of CSS and TS.

### F9 [P2] [static-inference] [novel] Body-wide `user-select:none` and a stale allowlist block copying diagnostics
- **Location**: `apps/polyclave-app/ui/src/styles/base.css:11-16`; the allowlist selector is at `:14`
- **Problem / Drift / Redundancy**:
  - The whole body is non-selectable. The allowlist names `.file-output`, `.diff-pre` and `.mem-body`, which no longer appear anywhere in `ui/src/**/*.ts`.
  - Text the user therefore cannot select:
    - the Files viewer (`.file-view`) and memory content;
    - Worker error details (`.card-sub`);
    - commit, scope-violation and host-check rows (`.path`);
    - SHAs (`.sha`), run ids and evidence facts.
  - The main loop of the tool is "inspect, then decide", so users end up retyping SHAs and error text. Diff bodies (`pre`) remain selectable.
- **Action & Blast Radius**: Limit `user-select:none` to chrome (buttons, pills, tabs, nav), or swap the dead selectors for `.file-view, .card-sub, .path, .sha, .evidence-fact` plus the memory body. About ±3 LOC of CSS.

### F10 [P2] [static-inference] [novel] `pagehide` aborts the event stream permanently
- **Location**: `apps/polyclave-app/ui/src/app.ts:461` (`window.addEventListener('pagehide', () => stop.abort(), {once:true})`), `:436` (`startFollow` returns once `stop.signal.aborted`)
- **Problem / Drift / Redundancy**:
  - A page restored from the back/forward cache fires `pageshow` with `persisted`, but nothing restarts the follow loop. The only `AbortController` is already aborted.
  - Phone Safari does this whenever the user switches apps and returns.
  - The page keeps the last snapshot and shows no sign of being disconnected until a manual reload. The Tauri desktop is unaffected.
- **Action & Blast Radius**: Use a fresh controller per connection. On `pageshow` with `persisted`, call `sync()` and `startFollow()` again. About +6 LOC.

### F11 [P2] [static-inference] [novel] Every `change` refetches everything and rebuilds the whole DOM
- **Location**:
  - `apps/polyclave-app/ui/src/app.ts:205-243`: `sync()` makes 17 parallel GETs, then messages and memory.
  - `:246-249`: a 60 ms debounce with no in-flight guard.
  - `views/chat.ts:336-368`: the full history is rebuilt.
  - `views/inspector.ts:588-591`: one more `api.run` per render.
- **Problem / Drift / Redundancy**:
  - Each `change` frame costs about 19 requests, including endpoints for paused features: councils, mesh, evolution, skills, community and notification channels.
  - `appliedSeq` discards stale results but does not avoid the work. Bursts keep overlapping snapshots in flight.
  - Each re-render rebuilds:
    - every message through `richText` (7 `Int32Array`s per `inline()` call);
    - the queued tray;
    - the inspector.
  - It is the shared root of F3, F7 and F19. It also collapses expanded thinking cards on every sync: `thinkCard()` defaults to closed, while host groups survive through `expandedHostGroups`.
- **Action & Blast Radius**:
  - Batch 9: put a topic in the `change` payload and refetch only the affected slices. Allow one sync in flight plus one queued.
  - Keep expanded think-card ids in a Set.
  - Short term: drop the paused endpoints (F27), about −8 calls per sync with no behaviour change.

### F12 [P2] [needs-host-verification] [known] Unscoped Tauri IPC gives the full bearer to any webview script
- **Location**:
  - `apps/polyclave-app/src-tauri/tauri.conf.json:8` (`withGlobalTauri: true`), `:11` (CSP).
  - `src-tauri/src/shell.rs:212-213` (`local_connection`), `src-tauri/src/keyring.rs:83-131`.
  - There is no `capabilities/` directory and no app ACL manifest.
- **Problem / Drift / Redundancy**:
  - Tauri v2 lets every window call app-defined commands unless an app manifest is configured, and this crate configures none.
  - `local_connection` returns `{origin, bearer}`: the full local-auth token, not a scoped device token, to any script in the window. `withGlobalTauri` also puts the IPC on `window.__TAURI__`.
  - The keyring commands accept any validated profile id. They can overwrite or clear a key but never read it.
  - `style-src 'unsafe-inline'` appears unneeded:
    - `ui/index.html` has no `style=` attributes;
    - `ui/src` never calls `setAttribute('style')` or creates `<style>`;
    - styles are written through CSSOM, which CSP does not restrict, including `h('div',{style:…})` at `settings.ts:215`, assigned as a property.
  - There is no script-injection sink today (see Safety constraints), so this is defence in depth.
  - Secret hygiene: `delete_key` writes an empty secret (`keyring.rs:123-124`) instead of deleting the item. "Delete key" and uninstall therefore leave empty `Polyclave.Provider.*` items in Keychain or Credential Manager.
- **Action & Blast Radius**:
  - Add `capabilities/main.json` that grants only the 4 app commands to the `main` window, with no remote URLs.
  - Set `withGlobalTauri: false` and invoke through a 3-line wrapper in `sse.ts` and `settings.ts`.
  - Try `style-src 'self'` once F18 can catch regressions.
  - Use a real credential delete in `delete_key`.
  - About +15/−5 LOC. Neither IPC caller (`sse.ts`, `settings.ts`) changes behaviour.
- **Host Verification Command**: `cd apps/polyclave-app/src-tauri && cargo tauri dev`, then in the webview DevTools run `await window.__TAURI__.core.invoke('local_connection')`. Today it returns the bearer. After the fix, the global should be gone and only the main window's own code should be able to call the command.

### F13 [P2] [needs-host-verification] [novel] No navigation or new-window policy for external links in the Tauri window
- **Location**:
  - `apps/polyclave-app/ui/src/views/elements.ts:85-104`: markdown links get `target=_blank`.
  - `views/inspector.ts:499`: the PR link.
  - `src-tauri/src/shell.rs`: the builder registers no `on_navigation` guard, no new-window handler and no opener plugin.
- **Problem / Drift / Redundancy**:
  - Every external link the UI renders opens with `target=_blank`, so the result depends on the engine:
    - WebView2 (Windows) by default opens a separate, unmanaged window;
    - WKWebView (macOS) silently drops `_blank` when no UI delegate exists, so PR and markdown links may do nothing.
  - Neither engine is tested (F18).
  - With no navigation guard, any future same-window link would load remote content inside the privileged webview.
- **Action & Blast Radius**:
  - Add an opener (`tauri-plugin-opener` or the `open` crate), plus an `on_navigation` guard that allows only the app origin and `http://127.0.0.1:4310` and sends http(s) links to the system browser.
  - About +20 LOC.
- **Host Verification Command**: On both macOS and Windows, in `cargo tauri dev`, click a PR link (`[data-pr-link]`) and a markdown link in a Hub message. Record whether the system browser opens, an in-app window opens, or nothing happens.

### F14 [P2] [static-inference] [known] build.rs silently changes what ships
- **Location**:
  - `apps/polyclave-app/src-tauri/build.rs:5-12`: the `TAURI_CONFIG` override.
  - `build.rs:18-70` (`make_icon`).
  - `tauri.conf.json:6` (`frontendDist: "../ui-shell"`).
- **Problem / Drift / Redundancy**:
  - With `ui/dist/index.html` present, the build silently overrides `frontendDist` to `../ui/dist`. Otherwise it embeds the placeholder page that only says "daemon remains running". A stale `dist` is embedded just as quietly.
  - The effective config therefore differs from `tauri.conf.json`, which misleads anyone auditing dist or CSP.
  - `make_icon` writes untracked `icons/icon.png` and `icons/icon.ico` into the source tree on every build and calls `.expect()` on the result, so a read-only checkout cannot build the shell.
- **Action & Blast Radius**:
  - Point `frontendDist` at `../ui/dist`. Fail release builds when it is missing, and emit `cargo:warning=` on the dev fallback.
  - Generate icons into `OUT_DIR`, or commit them.
  - About −10/+6 LOC.

### F15 [P2] [static-inference] [novel] DESIGN.md drift (D1)
- **Location**: `DESIGN.md:1-16,13,15,16,17-325,327-573,576,605,607,626,634`
- **Problem / Drift / Redundancy**:

| Doc line | Design says | Implementation | Judgement |
|---|---|---|---|
| `:15` | CUA Desktop Mutex and Reclaim: a status-bar lock and a one-click Reclaim in Settings | no lock indicator and no Reclaim control (grep for `reclaim` or `cua` in `ui/src` finds nothing) | update the doc, or open a ticket |
| `:13`, `:16` | Mesh nodes, ntfy/UnifiedPush, Evolution, Skills and Community described as shipped v5 UI | paused features | update the doc; mark paused or remove along with F27 |
| `:1-16` vs `:17-325` | v5 summary bullets placed above the YAML token front matter, which `:576` calls part of "the archived Node UI" | the front matter is not at the top of the file, and the v5 summary sits inside the region marked archived | fix the structure: front matter first, summary into the v5 section |
| `:327-573` | about 250 lines of the archived design system kept inline next to v5 (`:574-635`) | some archived rules still bind (`:480` field preservation, F3); others are obsolete | split: move the archive to `docs/`, restate the binding rules in v5 |
| `:605` | Needs you = "count of runs waiting for review" | runs + councils + gates (`state/store.ts:104`) | update the doc; the code is better |
| `:607` | the `Auto` cut-crystal toggle | the toggle exists but nothing reads it (F21) | cut the UI and the doc line |
| `:626` | one FrameClock, sleeping at 0 fps | Pet Stage loop (F5) and Topology loop (F4) | fix the code to match the design |
| `:634` | "Contract types come from the generated `src/generated/proto.ts`" | `api/client.ts` hand-writes `LiveTurnSummary`, `SessionWithTurn`, `Profile`, `HubMessage`, `TicketIntent`, `CommitSummary`, `RunDetail`, `ProviderUsage`, `Mandate` and `RunRequest`, none of which the CI proto sync checks | generate them (Batch 9 seam) or soften the doc |

- **Action & Blast Radius**:
  - Docs only: about 250 lines move to an archive file.
  - The `:634` item is a Batch 9 seam: export the remaining DTOs from `polyclave-proto` so the UI contract gets checked.

### F16 [P2] [static-inference] [novel] UI hard-codes model policy and server strings
- **Location**: the model policy and server strings the UI hard-codes:
  - `apps/polyclave-app/ui/src/views/flows.ts:216,224`: `'claude-sonnet-4-6'` is the default reviewer model when no defaults or preset exist.
  - `views/model-select.ts:10`: `DEEPSEEK_ORDER` (also written into DESIGN.md:606).
  - `views/chat.ts:388`, `views/settings.ts:532,576` and the `ui/index.html` vial label: a fixed 512000-token context window.
  - `vendorOf` heuristics in `state/store.ts`.
  - `views/evidence.ts:25,28`: string-matches `scm_observer.rs:57` and `classify.rs:69`.
- **Problem / Drift / Redundancy**:
  - Batch 9 makes model tables, floors (spec decision 39, `:179-193`) and context windows host-owned. Today, changing a model needs a UI release.
  - The context vial and the "largest prompt" percentage are wrong for every model whose window is not 512K.
  - If a server message changes, the evidence classification silently stops matching.
- **Action & Blast Radius**:
  - Serve `context_window`, the default reviewer model and the display order with the profile or model table.
  - Export the two evidence constants through generated `proto.ts`.
  - About −15/+10 LOC of UI, plus fields on the `polyclave-proto` DTOs.

### F17 [P2] [static-inference] [novel] Sidebar and status-bar counts include hidden projects
- **Location**: `apps/polyclave-app/ui/src/views/sidebar.ts:23-24` (global "N running"), `views/statusbar.ts:51` (`count('running')`, `count('needs_review')`, `count('done')` over all `S.runs`)
- **Problem / Drift / Redundancy**:
  - DESIGN.md:656 says hidden projects are excluded from the sidebar and the overview, and that the attention count and its badges exclude them. `needsReview()` and the Needs-you badge already do this.
  - The sidebar meta and the status bar do not. A hidden project with stuck runs therefore shows "review 2" in the status bar while Needs-you shows 0, and nothing shown can be opened without un-hiding the project.
  - `hidden-projects.mjs:309` checks only `#needs-count`.
- **Action & Blast Radius**: Apply the same visibility predicate in both places (about +2 LOC) and extend `hidden-projects.mjs`.

### F18 [P2] [test-evidenced] [known] E18 not met: browser CI is Chromium-only and mocked, so 1440/375 sign-off is still manual
- **Location**:
  - `.github/workflows/check.yml`: browser tests run on the Chrome channel only, on macOS and Windows.
  - `apps/polyclave-app/ui/tests/offline-browser.mjs`: WebKit runs only when `POLYCLAVE_WEBKIT=1`, which CI does not set.
  - All 26 `ui/tests/*.mjs` route-mock the daemon.
- **Problem / Drift / Redundancy**:
  - Never automated:
    - WKWebView, the engine of the macOS desktop;
    - the Tauri origin and bridge (`local_connection`, keyring);
    - the real daemon contract, including the hand-written DTOs from F15;
    - server-sent `resync_required`;
    - bfcache restore (F10);
    - Worker chat, the Files panel and `Auto` (no tests at all).
  - Each UI job in HANDOFF 8.2–8.3 needed a manual hand check by the merge reviewer (see Frequency claims). The 375 px overflow in 8.2 B was found by hand.
- **Action & Blast Radius**: Add one CI job, `ui-e2e`:
  1. Build `polyclaved` and `ui/dist`. Start the daemon on an ephemeral port with a fixture state dir that contains:
     - runs and PR gates in every status;
     - long host notices;
     - a hidden project.
  2. Run Chromium and WebKit at 1440×900 and 375×812, asserting:
     - no horizontal overflow;
     - no external requests;
     - zero `console.error` and `pageerror`;
     - 44 px touch targets on phone;
     - one ARIA snapshot per main view.
  3. Upload screenshots as artifacts, replacing new JPEGs in `handcheck/`.
  4. Add a stub test for `window.__TAURI__.core.invoke`.

  Items that stay manual (OS notifications, Keychain and Credential Manager prompts, tray, real WebView2 and WKWebView windows) move to a short per-release checklist instead of per-job checks. Cost: +3–5 min of CI and no product code.

### F19 [P2] [needs-host-verification] [known] `hub-hygiene.mjs:121` flake: the click races a re-render with no retry
- **Location**:
  - `apps/polyclave-app/ui/tests/hub-hygiene.mjs:119-121`: wait until visible, then click `withdraw-42`, with no retry.
  - The mechanism runs through:
    - `ui/src/api/sse.ts:98-101,137-139` (reconnect plus synthetic `resync_required`);
    - `ui/src/app.ts:253-260` (full `sync()` and re-render);
    - `ui/src/views/chat.ts:308-330` (queued tray rebuilt on every render).
- **Problem / Drift / Redundancy**:
  - The mock `/api/events` replies with `': ready\n\n'` and ends. `follow()` then reconnects with backoff, and the delay resets only after a data frame.
  - Each reconnect emits a synthetic `resync_required`, which causes a full re-render every ≤ 2.5 s and replaces every `.queued-item`.
  - Playwright `click()` resolves the element, waits for it to be stable, and then dispatches. A re-render in that window lands the click on a detached node, so the withdraw never happens and the next `waitForFunction` times out.
  - The same test documents this race for the Review panel (`:91-93`) and wraps that part in a retry loop. Line 121 has no retry.
- **Action & Blast Radius**:
  - Test: keep the mock stream open (write without `res.end()`), so the test does not run under a reconnect storm.
  - Product: reuse queued-tray nodes by id, or skip unchanged sections (F11).
  - About +5 LOC of test code.
- **Host Verification Command**: `cd apps/polyclave-app/ui && npm ci && npm run build && for i in $(seq 1 50); do node tests/hub-hygiene.mjs >/dev/null 2>&1 || echo "FAIL $i"; done`
  - Expect occasional `FAIL` lines before the fix and none after making the mock stream persistent.

### F20 [P2] [test-evidenced] [known] UI sandbox gap: Workers cannot typecheck, build or test the UI
- **Location**: `apps/polyclave-app/ui/package.json` (dev toolchain not installed), `apps/polyclave-app/ui/build.mjs` (copies `qrcode-generator` from `node_modules`)
- **Problem / Drift / Redundancy**:
  - In this sandbox there is no `ui/node_modules`, no `ui/dist` and no Playwright browser cache. Headless system Chrome fails with "Failed to create a unique user data directory".
  - So a Worker that changes `ui/src` cannot run `typecheck`, `build` or any `tests/*.mjs`, and every UI change is first verified by a human. This matches PLAN-ISSUES.md:1077 and :1353.
- **Action & Blast Radius**:
  - Pre-seed a read-only `ui/node_modules` and Playwright Chromium in the Worker cache, the same way as the cargo cache. Launch browsers with a profile directory under the writable temp dir.
  - Or run the UI checks host-side in the job-branch gate.
  - Owner: Slice 5b or gate-pipeline. No product code.

### F21 [Cut] [static-inference] [novel] The `Auto` toggle does nothing
- **Location**: `apps/polyclave-app/ui/index.html:96`, `ui/src/app.ts:333-339,389,394-397`, `ui/src/styles/composer.css:117-122`, 4 i18n keys in each language
- **Problem / Drift / Redundancy**:
  - Reachable on every composer, and it toggles `aria-pressed`. No code reads it and no request carries it.
  - DESIGN.md:607 promises it as a feature, so it misleads users. No test references `#auto`.
- **Action & Blast Radius**: Delete it, about −20 LOC plus 8 i18n lines, or give it a defined meaning in Batch 9. Blast radius: none.

### F22 [Cut] [static-inference] [novel] Two model selectors for one setting
- **Location**: `apps/polyclave-app/ui/index.html:95` (`#model-pill`), `ui/src/app.ts:331`, `ui/src/views/chat.ts:378-380`; the header selector is `#provider` (DESIGN.md:606)
- **Problem / Drift / Redundancy**: Both controls open the same model menu. The pill takes composer width at 375 px, where 8.2 B recorded an overflow.
- **Action & Blast Radius**: Keep the header listbox and delete the pill, about −10 LOC plus CSS. Update the `offline-browser.mjs` selector.

### F23 [Cut] [static-inference] [novel] The 46-line `displayStatus` switch could be a lookup
- **Location**: `apps/polyclave-app/ui/src/views/inspector.ts:19-64`; `runLabel` in `state/store.ts` has the same shape
- **Problem / Drift / Redundancy**: Nearly every case returns `t('inspector.status.<same name>')`.
- **Action & Blast Radius**: Use a typed `Record<Status, Key>`, or a template key with a fallback. About −40 LOC, and only the i18n key typing is affected.

### F24 [Cut] [static-inference] [novel] Settings state preservation used only on language change
- **Location**: `apps/polyclave-app/ui/src/views/settings.ts:505-514,561-573` (the `pcInit`, `pcChange` and `seatState` snapshot and restore)
- **Problem / Drift / Redundancy**: It runs only when the UI language changes while Settings is open, a one-time action. It costs about 25 LOC.
- **Action & Blast Radius**: Re-open Settings fresh after a language change instead. About −25 LOC. First check whether `i18n-zh-cn.mjs` asserts the preservation.

### F25 [Cut] [static-inference] [novel] Field-by-field fallbacks for older daemons and a provider kind with no backend
- **Location**:
  - `apps/polyclave-app/ui/src/api/client.ts:20-23` and `ui/src/views/chat.ts:124`: the `metadata_json` fallback.
  - `api/client.ts:28`: `evidence?`, commented "absent from older daemons".
  - `views/settings.ts:72`: `anthropic_compat` in the Keys filter.
- **Problem / Drift / Redundancy**:
  - The daemon itself serves the browser UI, so the only version skew is a new desktop against an older separately installed service daemon. Per-field fallbacks handle that piecemeal.
  - `anthropic_compat` has no backend (`api_provider.rs:60` matches only `openai_compat`). Its Keys row could only lead to a failed save.
- **Action & Blast Radius**: Replace the fallbacks with one version check that refuses a skewed daemon with a clear message. Drop `anthropic_compat`. About −10 LOC; first check that the `ui/tests` fixtures no longer send `metadata_json`.

### F26 [Cut] [static-inference] [novel] Dead i18n keys and stale CSS selectors
- **Location**:
  - `apps/polyclave-app/ui/src/i18n.ts` keys with zero references outside `i18n.ts`: `sidebar.projectHidden`, `conversation.workspaceHub`, `composer.memory`, `settings.usageTokens`, `settings.usageCost`, `settings.usageTurns`.
  - `ui/src/styles/base.css:14`: `.file-output`, `.diff-pre`, `.mem-body`.
- **Problem / Drift / Redundancy**:
  - i18n is otherwise lean: 691 keys per language, no duplicates, zh-CN completeness checked by the type system, and a minimal runtime (`t`, `applyStaticI18n`, `setLangPref`).
  - The only bloat beyond these keys is the paused-feature keys in F27.
- **Action & Blast Radius**: Delete 12 i18n lines and 3 selectors, folded into F9.

### F27 [Cut] [static-inference] [known] UI for paused features
- **Location**: `apps/polyclave-app/ui/src/views/settings.ts:158-296`, `views/inspector.ts:300-389`, `views/flows.ts:99-127`, `api/client.ts`, `app.ts:205-243`
- **Problem / Drift / Redundancy**: All of it renders unconditionally and is backed by live endpoints. None of it appears in real runs in HANDOFF 8.2–8.4c. LOC are approximate, TypeScript only.

| Feature | UI code | API / sync | i18n keys (×2 languages) | Tests to update |
|---|---|---|---|---|
| Council | `inspector.ts:300-389` (~90), `flows.ts:99-127` (~29), `store.ts` `awaitingCouncils`, council subtab | 3 client functions, 1 sync call | ≥17 | `offline-browser`, `attention-count` |
| Mesh nodes | `settings.ts:158-212` (~55) | 3 client functions, 2 sync calls | 9 | `offline-browser` |
| Evolution / Skills | `settings.ts:246-281` (~36) | 6 client functions, 2 sync calls | 17 | `offline-browser` |
| Community drafts | `settings.ts:283-296` (~14); "Enable & preview" turns opt-in on with no way to turn it off | 2 client functions | 5 | none |
| ntfy / UnifiedPush (candidate; not on the plan's paused list) | `settings.ts:214-244` (~31) | client functions, 1 sync call | 10 | `offline-browser` |
| Pet Stage | F5 (437) | none | 4 | `offline-browser` |

- **Action & Blast Radius**:
  - Total: about 0.75k LOC of TypeScript, about 124 i18n lines and CSS, plus about 8 of the 19 sync calls (F11).
  - UI only, provided Slices 3 and 4 decide separately on removing the daemon routes.
  - `totalNeedsCount` loses its council term. DESIGN.md:13 and :16 change with it (F15).
  - Keep ntfy if the author relies on phone wake-ups. If Community stays, add the missing switch to turn opt-in off. No invariant is touched.

## Not Checked
- No browser or Tauri runtime was available, and no screenshots were taken. F4, F12, F13 and F19, and every layout or overflow claim, are unverified at runtime.
- Real-device and Windows checks still needed:
  - WebView2 vs WKWebView link and new-window behaviour, and the IPC origins (`http://ipc.localhost`, `http://tauri.localhost`);
  - Keychain and Credential Manager prompts;
  - tray, notifications and `RunEvent::Reopen`;
  - the effect of `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP` on F1;
  - whether the SCM observer fails a gate when its PR is closed on GitHub, which decides whether F2 has a GitHub-side workaround.
- `ui/tests/*.mjs` were only grepped, never executed. The test mapping in the complexity table is by filename and grep. `handcheck/` image contents were not opened.
- `ui/package-lock.json` and dependency versions were not audited (Slice 7 covers `ui/package.json`). Daemon behaviour beyond the cited lines belongs to Slice 4.
- Not covered:
  - zh-CN wording quality (out of scope, §1.2);
  - screen-reader accessibility beyond the ARIA attributes visible in code;
  - the Linux build: `build.rs` gates everything behind macOS/Windows, and Linux is not a target.

VERDICT: REQUEST CHANGES