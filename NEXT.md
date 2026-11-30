# Next job: Simplified Chinese (zh-CN) UI

Owner decision 2026-11-29: add a Chinese UI now (strings and a language switch only), dispatched through Polyclave itself.

- **Work list**: `docs/superpowers/plans/2026-11-29-polyclave-v5-ui-zh-cn.md` (Tasks 1–3, one commit each, exact messages from the work list).
- **Worker**: Polyclave Run, `codex` / `gpt-6.1-terra` / effort `medium`; Task N+1 starts from Task N's verified run branch.
- **Reviewer**: Polyclave Run, `claude` / `claude-sonnet-5-5` / effort `medium`, after every Task.
- **Rules**: `AGENTS.md`; do not change existing tests; no new dependencies; host runs `tsc`, `build`, `test:browser` and `scripts/privacy-scan.sh` after every Task.
- **After**: P0 from the 2026-11-29 handover in `HANDOFF.md` (host-enforced cross-vendor review, `ReviewMode::Off` semantics, diff cap, single-account PR Gate, CUA shell removal, weekly Evolution).
