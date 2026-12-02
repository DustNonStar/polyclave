# Polyclave v5 — batch 6A Task D fixes

- **Base:** latest `main`. Batch 6A Tasks A, B1 and C are merged; Task D live checks found the problems below (`HANDOFF.md`, "Batch 6A Task D — live checks").
- **Decisions:** spec decisions 19 and 20 (2026-12-01).
- **Models (user):** Workers `agy` / `gemini-4-hydrogen-medium`; reviews `claude` / `claude-sonnet-5-5` / effort `medium`.
- **Ticket paths:** `crates`, `bins`, `PLAN-ISSUES.md`.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, privacy scan, native macOS and Windows CI on the merged head.
- **Dispatch:** Run 1 = D1 then D2 (both touch the agy bridge); Run 2 = D3. They run in parallel from `main`.

## Hard rules

Batch 6A hard rules apply. In addition:
1. **No secret handling in Polyclave code.** Polyclave never reads, copies or logs the contents of a vendor login file. It only links the file into the isolated home.
2. **Existing tests:** you may update existing tests only where they assert (a) the dsh isolated-home file list, (b) the dsh `--patch` argument list or overlay contents, (c) that agy or dsh Workers start without external isolation, or (d) the `ClaudeIsolation` trait or type names if you generalize them. Record each changed assertion (old and new) in `PLAN-ISSUES.md`. Anything else: stop and ask.
3. **Self-review:** run the five-question adversarial self-review (`docs/LESSONS.md` §18) before `commit_and_stage`, and separate what you verified offline from what needs the host.

## Task D1 — Confine agy and dsh Workers with the host Seatbelt profile

Commit `feat(os): confine agy and dsh workers with the host seatbelt profile`.

Facts (Task D, real agy): a Worker launched as `agy acp --sandbox` wrote `/tmp/polyclave-hc/batch6a/outside.txt` and `<worktree>/.git/sandbox-probe`. Claude Workers already run under `MacosSeatbeltIsolation` (`crates/polyclave-adapters/src/claude.rs`), enforced in `crates/polyclave-core/src/runner.rs` (`ClaudeIsolationUnavailable`). `requires_external_isolation` in `crates/polyclave-adapters/src/lib.rs` is declared but never consulted.

Do:
1. Generalize the Seatbelt isolation so it can confine any Worker vendor (rename the trait/type if that is cleaner; see hard rule 2). The profile's write roots are the worktree, the staging root, that vendor's isolated home (`<state>/isolated-homes/<vendor>`), and `<state>/tmp`; reads stay as for Claude, plus that vendor's isolated home and the files linked into it.
2. Network: keep Claude's rules (443, DNS, MCP port, configured proxies). For `dsh`, also allow outbound TCP to loopback ports named by `baseURL` entries in the user's dsh provider config that point at `localhost`/`127.0.0.1` (for example LM Studio `1234`, MTPLX `8000`), parsed from the same file Task D3 layers in; if that file is absent, add nothing.
3. Set `requires_external_isolation: true` for `agy` and `dsh`, and make the runner consult it for every vendor: a Worker whose vendor requires isolation and has none available is refused with a clear reason (same shape as the Claude refusal). Windows: no Seatbelt, so agy and dsh Workers are refused there with that reason.
4. agy runs through `polyclaved __agy-acp-bridge`; confine the agy process (wrap the bridge launch so the agy child inherits the profile, or wrap agy inside the bridge — pick one and explain). agy may need extra writable paths for its own runtime under its isolated home; find them empirically with a fake or by reading agy's behaviour, never by widening to `$HOME`.
5. Defence in depth for agy Workers: in the Worker permission policy, answer `reject_once` (the option of kind `reject_once` if offered, else cancel) for a tool call of kind `edit`, `delete` or `move` whose `locations[].path` (or `rawInput` path fields) resolves outside the worktree. Keep allowing other calls as today.
6. Tests: profile text for agy and dsh (write roots, loopback ports for dsh), refusal when isolation is required but unavailable, the permission-policy path check (inside allowed, outside rejected, missing path → allowed as today for non-edit kinds), and that Codex is unaffected.

## Task D2 — Report denied tool calls when agy ends a turn without text

Commit `fix(agy): report denied tool calls when agy ends a turn without text`.

Facts (Task D, real agy): when any tool call is denied (whether the client answers `cancelled` or selects `reject_once`), agy ends the turn with `stopReason: end_turn` and sends no `agent_message_chunk`. The bridge then prints only `init` and a `SUCCESS` result, and the Hub stores an empty reply as a successful turn.

Do:
1. In the bridge (`crates/polyclave-adapters/src/acp.rs`), remember each denied permission request's `toolCall.title` (or `name`) and `kind`. If the turn ends with no agent text and at least one denial, emit one text event before the result, for example: `Polyclave denied: <title> (<kind>). The agent ended its turn without a reply.` Keep the result status as today.
2. Tests: fake agy that requests an `edit` permission, gets denied, and ends the turn silently → the bridge output contains the host text and then the result; a turn with text and a denial is unchanged.

## Task D3 — dsh uses the user's own login and all configured models

Commit `fix(dsh): use the user's dsh login and configured models`.

Facts (Task D, real dsh, verified by the lead):
- `~/.dsh` has no `auth.json` or `credentials.json`; the login is `~/.dsh/.credentials.yaml`. The `headless` profile disables the `credentials` plugin, so dsh cannot resolve the key from an isolated `DSH_HOME`.
- Linking `.credentials.yaml` into the isolated home and adding `- id: credentials` / `disabled: false` to the overlay makes headless dsh authenticate.
- The user's other models are defined in `~/.dsh/profiles/headless/cordis.patch.yml` (providers such as `lmstudio`, `mtplx`, `nvidia`; key names only). Passing that file as an extra `--patch` layer, before Polyclave's overlay, makes them usable; `agent-default-model` with `provider: nvidia` and `model: z-ai/glm-5.3-flash` completed.

Do:
1. `prepare_isolated_home` for `dsh` links `.credentials.yaml` (keep the existing names only if they exist; do not create files).
2. The dsh overlay (Worker, Hub, PR Gate reviewer) always contains `- id: credentials` with `disabled: false`.
3. If `<user dsh home>/profiles/headless/cordis.patch.yml` exists, pass it as a `--patch` layer before the overlay (`--profile headless --patch <user> --patch <overlay>`). Read the user dsh home from `DSH_HOME` if set, else `~/.dsh`. Never copy or modify it.
4. Model selection is "provider + model": a model string `provider/model-id` splits on the first `/` (provider ids never contain `/`); a string without `/` means provider `deepseek-official`; `default`, empty and whitespace mean no `agent-default-model` entry (as today). So `nvidia/z-ai/glm-5.3-flash` → provider `nvidia`, model `z-ai/glm-5.3-flash`.
5. Same for the Hub (`dsh_cli`) and the one-shot PR Gate reviewer.
6. Tests (offline, strict fake dsh): the isolated home has a `.credentials.yaml` link when the source exists; overlay contains the `credentials` entry; argv order with and without the user headless patch; provider/model splitting cases; no secret value appears in argv, env or logs.

## Done means

Both Runs pass the gates and a `claude` / `claude-sonnet-5-5` / `medium` review; the lead then re-runs the Task D live checks: agy Worker cannot write outside its worktree; dsh Worker canary reaches R1 `done`; agy and dsh PR Gate reviewers on the scratch repository.

## Task D4 — Let confined dsh and agy Workers start (found in the Task D re-run)

Commit `fix(os): let confined dsh and agy workers start under the seatbelt profile`.

Facts (lead, 2026-12-02, reproduced with the exact profile Polyclave generated, run by hand with `sandbox-exec -f`):
- After D1–D3 merged, both live Workers failed under the profile: dsh with `No usable native binding found for node-addon-require-builtin-darwin-arm64`, agy with `language server failed to start: listen tcp 127.0.0.1:0: bind: operation not permitted`, then `session/new: Authentication required`.
- dsh: the cause is the state-directory read denial. With it removed dsh completes; keeping it and adding only `(allow file-read-metadata (literal "<state>") (literal "<state>/isolated-homes") (literal "<state>/worktrees") (literal "<state>/staging") (literal "<state>/tmp"))` also completes (`final.reason.kind == "completed"`), while `ls <state>` and reading another file in `<state>/tmp` stay `Operation not permitted`.
- agy: needs `(allow network-bind (local ip "localhost:*"))`, `(allow network-inbound (local ip "localhost:*"))` and outbound TCP to any loopback port (its language server listens on an ephemeral port), and needs read access to the user's login keychain (`~/Library/Keychains`), where agy keeps its login. With these, the real bridge under the profile completes a host MCP tool call, and an attempt to write outside the worktree is still refused and no file is created.

Do:
1. For every confined vendor, add a `file-read-metadata` allowance for the literal ancestors, inside the state directory, of every allowed root and config literal (the state directory itself and each intermediate directory). Do not allow `file-read-data` or directory listing on them.
2. For `agy` only: allow loopback `network-bind` and `network-inbound`, and outbound TCP to any loopback port; and do not deny reads of `~/Library/Keychains` (keep the system keychain denials and every other sensitive-read denial).
3. Keep Claude and dsh network rules as they are; keep dsh's sensitive-read denials including `~/Library/Keychains`.
4. Tests: profile text for all three vendors (metadata literals present; agy loopback bind/inbound/outbound and no user-keychain denial; dsh and Claude unchanged otherwise); a real `sandbox-exec` test on macOS that a profile can `stat` the state directory but cannot list it or read a sibling file in `<state>/tmp`.

## Task D5 — The requested model decides between a vendor's API profile and its CLI reviewer

Commit `fix(daemon): route a reviewer to the vendor cli unless its model belongs to an api profile`.

Facts (lead, 2026-12-02, Task D live check): a PR Gate with reviewer `dsh` / `default` (gate `g5175b1df`) failed with `provider credential is unavailable`. `HostReviewerExecutor::resolve_provider` and `check_available` (`bins/polyclaved/src/hub_api.rs`) prefer any registered `openai_compat` profile whose vendor is inferred as the requested vendor; the built-in `deepseek-api` profile is inferred as `Dsh`, so the review went to the DeepSeek API, whose key is not in Polyclave's keychain, instead of the user's logged-in dsh CLI. The same gate with reviewer `agy` (no API profile) reached `awaiting_human_approval`.

Do:
1. In `check_available` and `resolve_provider` (pass the requested model through; `ReviewWorktreeRequest` already carries it): use a vendor's API profile only when the requested model is listed in that profile's `models_json`; otherwise use the vendor's CLI reviewer when it resolves; else `Error::Credential` as today.
2. Tests: a `deepseek-api`-style profile registered and reviewer `dsh` with model `default` → the CLI path is chosen (`check_available` succeeds when a fake `dsh` resolves; `resolve_provider` returns the one-shot CLI provider); with model `deepseek-flash` → the API profile is chosen. The existing agy API-profile assertion (profile models `["m1"]`, spec model `m1`) must keep passing unchanged.

## Task D6 — Let confined agy and dsh Workers use their own pseudo-terminal

Commit `fix(os): let confined agy and dsh workers use their own pty`.

Facts (lead, 2026-12-02): the D5 agy Worker (Run `r306843cf`) committed its change but could not run any shell command (`run_command failed to create PTY: operation not permitted`), so it could not run the gates. Reproduced with the agy profile: `script` fails with `openpty: Operation not permitted`. Allowing `pseudo-tty`, `/dev/ptmx`, and `/dev/ttys*` only with the `com.apple.sandbox.pty` extension (terminals the sandboxed process allocates) makes `script` work, while writing to another session's terminal (`/dev/ttys000`) stays denied. Written by the lead, because agy Workers cannot run commands until this lands.

## Task D7 — agy Workers run without agy's own `--sandbox`

Commit `fix(agy): drop agy's own sandbox for host-confined workers`. Written by the lead; see the D7 entry in `PLAN-ISSUES.md` (agy's `--sandbox` writes into the user's real home and nests `sandbox-exec`, both impossible under the host profile, so the agy shell tool failed).
