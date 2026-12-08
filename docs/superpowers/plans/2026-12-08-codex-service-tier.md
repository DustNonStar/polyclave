# Job codex-tier: optional codex service tier for Worker runs

Branch: `lead/codex-tier` (after `gate-cleanup` merges).

Worker homes copy only `auth.json`, and `codex_args` passes no service tier, so Workers never get the codex priority tier. Copying the user's `config.toml` is ruled out because it would import their MCP servers and other settings.

### Task T1: optional codex service tier

- [x] **Step 1:** Add a global host setting holding an optional codex service tier, default unset, hidden from Worker, Hub and lead tools. Allow only values the codex CLI accepts; cite the source of the allowed list, and refuse any other value.
  Source: user codex config, 2026-12-08.
- [x] **Step 2:** When set, add `-c service_tier="<value>"` to codex Worker runs' argv; when unset, add nothing. The setting is threaded through the runner (polyclave-core). The Hub Turn uses the same setting only if trivial; otherwise use it for Workers only and say so.
- [x] **Step 3: acceptance.** Test through the real codex arg builder that the arg is present when set and absent when unset, an unknown value is refused, and Worker homes still receive only the files they received before.
- [x] **Step 4:** commit `feat(adapters): optional codex service tier for Worker runs`.

- **Review:** one `review_only` Run (`claude` `claude-sonnet-5-5`, medium) on the code range before the ready line.
- **Note:** The user plans to set it to "priority"; it is free until 2027-01-01 (user, 2026-12-08), after which it should be turned off.
