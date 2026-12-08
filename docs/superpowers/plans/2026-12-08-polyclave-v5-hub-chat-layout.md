# Polyclave v5 — 8.2 Hub chat: fixes (job A) and conversation-only layout (job B)

**Goal:** close the six hidden-project, session and label bugs and the queue tray (job A, no direction change), then make the Hub session's middle column the conversation only, with inline Run tags, collapsed host notices, a safe Markdown subset and a merge-reviewer sender label (job B, spec decision 48).

**Spec:** roadmap section "Batch 8.2"; decision 48 (job B only; job B does not start before the user approves it).

- **Base:** latest `main`. Job A on `lead/hub-chat-fixes`; job B on `lead/hub-chat-layout` after job A merges (they share `chat.ts` and `app.ts`).
- **Dispatch:** each Task is one Worker Run (`codex` / `gpt-6.1-terra` / `medium`); one `review_only` Run per job (`agy` / `gemini-4-hydrogen-medium`). Paste the fixed block from `scripts/lead/README.md` ("A Run") into every Run.
- **Ticket paths (job A):** `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json` (only to add tests to `test:browser`), `DESIGN.md`, `PLAN-ISSUES.md`.
- **Ticket paths (job B):** those of job A, plus `crates/polyclave-hub/src` and `bins/polyclaved/src` (for the reviewer label in the Hub prompt, option A), plus `apps/polyclave-app/ui/src/generated/proto.ts` and `crates/polyclave-proto/src` only if option B is chosen.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; under `apps/polyclave-app/ui`: `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; `bash scripts/privacy-scan.sh` prints `clean`; native macOS and Windows CI. Browser tests that need loopback run on the host.
- **Hand check (merge reviewer):** 1440 and 375 px for every Task; overflow check at 375 for every changed component.

## Global constraints

- No new dependencies (no Markdown library); the page makes no external requests.
- All text through `textContent` or DOM nodes; never `innerHTML`, `outerHTML`, `insertAdjacentHTML` or `document.write` on message text.
- Existing browser tests in `main` change only as AGENTS.md rule 4 allows (commit body names the test and the reason).
- Every new browser test is registered in `test:browser` and fails on the `main` it starts from; the report says how that was checked.

---

## Job A — `hub-chat-fixes`

### Task A1: one "visible Hub sessions" helper and hidden projects that stay hidden

Commit `fix(ui): hidden projects are never selected, loaded or listed`.

Bugs 2, 4, 5 and 6 from the roadmap.

- Add one helper in `src/state/store.ts`, `visibleHubSessions()`: Hub sessions whose `repo_cwd` is not in `S.hiddenProjects`. The sidebar, the Global Hub overview and the initial selection in `sync()` (`src/app.ts`, the line that falls back to `sessions.find(s => s.role === 'hub')`) all use it; no other copy of the filter remains.
- When the current session's project becomes hidden, move the selection to the last visible choice, else the first visible Hub session, else the Global Hub. Hiding clears `S.messages` and `S.memory` for it.
- Never request messages or memory for a hidden project's session: guard the loaders in `app.ts`, not only the callers.
- Remember the last visible selection (in `localStorage` under a Polyclave key) and use it on reload when it is still visible.
- "Show" in Settings → Projects: the sidebar follows the server's hidden list after the PUT returns. An older in-flight `sync()` must not overwrite it, so it is ordered by a sequence number, not a timer.
- Tests (new `tests/hidden-projects.mjs`, real page against the existing fake-API harness):
  - Hide the project of the open session: selection moves to a visible session; after that, zero requests for the hidden session's messages or memory over 2 s of live updates, counted by request interception.
  - Reload with a hidden project first in the list: the window opens a visible session with zero requests to the hidden one.
  - The Global Hub overview has no card for a hidden project.
  - "Show" puts the project back and it is still in the sidebar after the next two syncs.

### Task A2: live turn per session, vendor labels, queue tray

Commit `fix(ui): live turn per session, vendor labels and a clear queue tray`.

Bugs 1 and 3, and item 9.

- Bug 3: the live "thinking" text and the live box show only a turn whose `session_id` equals `S.selected`; deltas from other sessions are kept for those sessions, not rendered.
- Bug 1: one mapping function `vendorLabel(vendor)` in `src/state/store.ts`: `codex` → Codex, `claude` → Claude, `agy` → Antigravity, `dsh` → DeepSeek, anything else → the raw id. It replaces the `'codex' ? 'Codex' : 'Claude'` ternary in `runCard` and every other vendor label in the UI.
- Item 9: the queue tray shows each queued message in full (wrapped, scrollable past 6 lines), its sender, and the running turn's age, using the turn-liveness clock already in `chat.ts`.
- Tests (new `tests/chat-session-filter.mjs`):
  - Two Hub sessions; a live turn streams in session B while session A is open: nothing of B's text appears in A; switching to B shows it.
  - Runs of all four vendors show Codex, Claude, Antigravity and DeepSeek.
  - Two queued messages, each over 300 characters: both shown in full with sender and turn age.

---

## Job B — `hub-chat-layout` (after decision 48 and job A merged)

### Task B1: conversation-only middle column, Run tags, collapsed host notices

Commit `feat(ui): conversation-only hub column with inline run tags`.

- The middle column renders only messages; `runCard` is no longer placed in the message stream.
- A Run id of the open session inside message text (`r` + 8 hex, matched against `sessionRuns()`) renders as an inline tag (button, status tone); ids not in this session stay plain text. Clicking opens that Run's detail in the right panel (`inspector.ts`: status, attempt `n/max`, progress, Open), reusing `runCard(…, { compact: true })`. The right panel lists all of the session's Runs.
- Host messages render as one compact line; consecutive host messages collapse into one line "N host notices" that expands on click. A Hub reply is never below a collapsed group's fold.
- Tests (new `tests/chat-layout.mjs`): no `.run-card` in the middle column; a tag click opens the detail in the right panel; 5 consecutive host notices are one line and expand to 5; at 375 px no element in the middle column has `scrollWidth > clientWidth`.

### Task B2: safe Markdown subset

Commit `feat(ui): safe local markdown for messages`.

- Replace `richText` in `src/views/elements.ts` with a small parser that builds DOM nodes for headings, bold, italic, inline code, fenced code blocks, lists, block quotes, tables and links. Links: `http`/`https` only, `rel="noopener noreferrer"`, `target="_blank"`; any other scheme renders as text. No images and no raw HTML.
- Used for user, Hub and reviewer messages; host lines stay plain text.
- Tests (new `tests/markdown-safety.mjs`): each construct renders. XSS cases render as inert text, with no `script`, `img`, `iframe` or `on*` attribute in the DOM and no dialog fired: `<img src=x onerror=…>`, `<script>`, `[x](javascript:…)`, `[x](data:…)`, `` `<b>` ``, and HTML inside a code block. A 200 KB message renders in under 1 s.

### Task B3: the merge reviewer as a sender (option per decision 48; A shown)

Commit `feat(ui,hub): merge reviewer sender label`.

- The composer gets a "send as merge reviewer" toggle; the message is sent with `metadata.sender = "reviewer"`. The send API accepts that one value from the local token only and refuses it from paired devices.
- The UI shows the sender "Merge reviewer" with its own style.
- The Hub prompt builder prefixes such messages with a line naming the merge reviewer, so the Hub reads them as the reviewer, not the user.
- Tests: the daemon test asserts the prefix is in the Hub's prompt and a device token is refused; a browser test covers the toggle and the label.
