# Next job: P0 — PR Gate de-frictioning and host hardening

The zh-CN UI (owner decision 2026-11-29) is done on `dot/ui-zh-cn`; see the 2026-11-30 section of `HANDOFF.md`.

P0, from the 2026-11-29 handover in `HANDOFF.md` plus what the 2026-11-30 dogfooding found:
1. Host-enforced cross-vendor review (`reviewer vendor != worker vendor`, no same-vendor effort-only substitution in `crates/polyclave-hub/src/pr_gate.rs`).
2. `ReviewMode::Off` persisted on `pr_gates`; approval never arms auto-merge in Off mode; fix the approval card copy.
3. Remove the 24 KB review diff cap (`MAX_REVIEW_DIFF_BYTES`) in favour of chunked review with a file-coverage receipt.
4. Single-account GitHub / local-branch PR Gate mode; keep the five-item preflight as an optional `strict` policy.
5. A Run whose receipt reports `receipt_not_done` must not become `done` (go to `needs_review`).
6. Start the GitHub SCM observer in the background after the daemon serves (`bins/polyclaved/src/main.rs:103`).
7. Strip the empty CUA shell; weekly Evolution with a minimum real-run threshold.

Batch 1 (items 1, 2, 5, 6) work list: `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch1.md`. Items 3, 4, 7 and a host-derived `is_high_risk` follow in batch 2. Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`); reviewer: `claude` / `claude-sonnet-5-5` / `medium`.
