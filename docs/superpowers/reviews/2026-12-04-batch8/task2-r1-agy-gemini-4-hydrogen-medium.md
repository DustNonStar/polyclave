# Batch 8 Task 2 Code Review — Heterogeneity by Model Vendor

- **Commit range:** `f3b23ef..03a3484c86c963e1cd491da86fb229ac17cc74ac`
- **Plan reference:** `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md` (Global Constraints, Lead decision 3, Review Focus 3, Task 2)
- **Reviewer:** Antigravity (Gemini 4 Hydrogen Medium)
- **Verdict:** **REVISE**

---

## Blocking Issues

### 1. Failing existing test: `pr_gate_tool_reports_same_vendor_refusal`

- **Location:** `bins/polyclaved/src/hub_api/tests.rs:3470-3473`
- **What happened:** `PLAN-ISSUES.md` records that `pr_gate_tool_reports_same_vendor_refusal` updates `Error::ReviewerVendor` to `Error::ReviewerVendor(_)` and updates the old generic error string to `"author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"`. In the diff, `pr_gate_mcp_reports_same_vendor_refusal_as_tool_error` (`bins/polyclaved/src/hub_api/tests.rs:3436`) was updated, and `pr_gate_tool_reports_same_vendor_refusal` updated the `matches!` pattern on line 3469, but lines 3470-3473 still assert the old message:
  ```rust
  assert_eq!(
      err.to_string(),
      "reviewer vendor must differ from the author vendor"
  );
  ```
- **Observed failure:** Running `cargo test --locked -p polyclaved --bin polyclaved pr_gate_tool_reports_same_vendor_refusal` fails at `bins/polyclaved/src/hub_api/tests.rs:3470:5` because `err.to_string()` is `"author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"`.
- **Required fix:** Update the expected string in `bins/polyclaved/src/hub_api/tests.rs:3472` to `"author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats"` as recorded in `PLAN-ISSUES.md`.

---

## Checklist Findings

1. **`ModelVendor`, `model_vendor()`, `is_heterogeneous()` (`crates/polyclave-proto/src/model_vendor.rs`) — PASS**
   - `ModelVendor` defines `Openai`, `Anthropic`, `Google`, `Deepseek`, `Minimax`, and `Other` with `#[serde(rename_all = "snake_case")]` and `#[derive(..., TS)]`.
   - `model_vendor(cli, model)` trims and lowercases via `model.trim().to_ascii_lowercase()`, maps empty strings and `"default"` to CLI defaults (`Codex -> Openai`, `Claude -> Anthropic`, `Agy -> Google`, `Dsh -> Deepseek`), maps `gpt-`/`o1`/`o3`/`o4`/`sol` prefixes to `Openai`, `claude-` prefix or `opus`/`sonnet`/`haiku` substrings to `Anthropic`, `gemini-` prefix to `Google`, `deepseek` prefix to `Deepseek`, `minimax` prefix to `Minimax`, and all unknown models to `Other`.
   - `is_heterogeneous(a, b)` returns `a != b && a != ModelVendor::Other && b != ModelVendor::Other`, ensuring `Other` is never heterogeneous to any vendor including `Other` (Lead decision 3).
   - `crates/polyclave-hub/src/pr_gate.rs` normalizes reviewer models via `normalize_reviewer_model` before calling `is_distinct_reviewer` and `model_vendor`, and `admit_pr_gate` defaults `None` author models from `lookup_author_launch` to `"default"`.

2. **`pr_gate.rs` admission and error sanitization — PASS**
   - `is_distinct_reviewer(spec: &ReviewerSpec, author_vendor: ModelVendor)` delegates to `is_heterogeneous(model_vendor(spec.vendor, &spec.model), author_vendor)`.
   - `lookup_author_launch` returns `(author_cli, author_model, _)`, used to compute `author_vendor`.
   - `Error::ReviewerVendor(String)` in `crates/polyclave-hub/src/lib.rs` formats `"{0}"` and `admit_pr_gate` constructs `"author model vendor: {author_vendor:?}; refused reviewer model vendors: {}; insufficient heterogeneous reviewer seats"`. Only `ModelVendor` variant names are included; no raw model strings, credentials, or filesystem paths are exposed.
   - `sanitized_gate_failure` returns the static string `"reviewer model vendor must differ from the author model vendor"`.
   - `bins/polyclaved/src/hub_api/http.rs` (`mcp` and `map_hub_err`) forwards `Error::ReviewerVendor(msg)` without leaking credentials or paths.

3. **Review Focus 3 — PASS**
   - `agy_claude_model_is_not_heterogeneous_to_claude_worker` (`crates/polyclave-hub/src/pr_gate.rs:7458-7478`) verifies a Claude Code Worker (`claude`/`default`) with an `agy` reviewer running `claude-opus-5.5` is refused with `Error::ReviewerVendor(_)` naming `Anthropic` for both author and reviewer.
   - `agy_gemini_reviews_claude_worker` (`crates/polyclave-hub/src/pr_gate.rs:7481-7499`) verifies the same Worker with an `agy` reviewer running `gemini-4-hydrogen-medium` is admitted.

4. **Generated TypeScript contract (`apps/polyclave-app/ui/src/generated/proto.ts`) — PASS**
   - `ModelVendor` is added to `decls!(...)` in `crates/polyclave-proto/src/lib.rs:27`.
   - `apps/polyclave-app/ui/src/generated/proto.ts:8` exports `export type ModelVendor = "openai" | "anthropic" | "google" | "deepseek" | "minimax" | "other";`, matching `crates/polyclave-proto/src/model_vendor.rs`.

5. **Existing test changes in `PLAN-ISSUES.md` — PASS (aside from Blocking Issue 1)**
   - The `crates/polyclave-hub/src/pr_gate.rs` test updates recorded in `PLAN-ISSUES.md` (`Error::ReviewerVendor` -> `Error::ReviewerVendor(_)`, `"agy"` -> `"gemini-4-hydrogen-medium"`, `"different-model"` -> `"default"`) preserve the original refusal and seat-count assertions without weakening coverage.

6. **Windows compatibility — PASS**
   - By inspection of all modified files, no `#[cfg(target_os = "macos")]` code, platform-specific imports, or hardcoded path separators were introduced.

---

## Verification Scope

### Verified directly in this review
- Full diff inspection (`git diff f3b23ef..03a3484c86c963e1cd491da86fb229ac17cc74ac`) and context reads of `crates/polyclave-proto/src/model_vendor.rs`, `crates/polyclave-proto/src/lib.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/lib.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `apps/polyclave-app/ui/src/generated/proto.ts`, and `PLAN-ISSUES.md`.
- `cargo fmt --all -- --check`: passed.
- `cargo test --locked -p polyclave-proto`: passed (9 unit tests including `model_vendor_maps_known_models`, `other_is_never_heterogeneous`, and `generated_types_match_source_control`; 1 doc-test).
- `cargo test --locked -p polyclave-hub --lib agy_`: passed (6 tests, including `agy_claude_model_is_not_heterogeneous_to_claude_worker` and `agy_gemini_reviews_claude_worker`).
- `cargo test --locked -p polyclaved --bin polyclaved pr_gate_tool_reports_same_vendor_refusal`: **failed** at `bins/polyclaved/src/hub_api/tests.rs:3470:5` (see Blocking Issue 1).

### Requires host/CI execution after revision
- Full `cargo clippy --locked --workspace --all-targets -- -D warnings`.
- Full `cargo test --locked --workspace`.
- UI checks under `apps/polyclave-app/ui`: `tsc --noEmit` and `npm run build`.
- `bash scripts/privacy-scan.sh`.
- Native macOS and Windows CI on the revised head.

*Note on `Co-authored-by:` trailer (spec decision 38): official vendor email address is not known to this agent, so no address was invented.*
