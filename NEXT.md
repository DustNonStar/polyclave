# Next job: Stage 3A — Role presets and 3-tier review modes

Stage 2 real-environment end-to-end acceptance (`V1`–`V5`) passed on `main@f0021e8`, and dual-platform CI (`macos-latest` and `windows-latest`) is green on `main@97a36ca`.

Assigned coding job (for Codex):

- **Work list**: `docs/superpowers/plans/2026-11-28-polyclave-v5-stage3a-role-presets-review-modes.md`
- **Base / Branch**: branch `codex/stage3a-role-presets` from latest `main` (one commit per Task 1–5 with the exact commit messages in the work list).
- **Rules**: follow `AGENTS.md` and `docs/LESSONS.md` (#15, #16, #18). Do not bump SQLite `user_version` (keep `10`); use live-schema additive upgrade. Do not run real `codex` / `claude` CLIs. Run the full Rust + UI + privacy-scan gates and include the 5-point adversarial self-check in `HANDOFF.md`.
