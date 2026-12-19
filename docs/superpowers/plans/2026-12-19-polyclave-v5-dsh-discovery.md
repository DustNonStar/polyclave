# dsh-discovery · Apply the existing MCP filter to model discovery

The DSH launch paths already build a role overlay. The separate HTTP profile discovery path passes the headless user patch alone to --dump-config. This is a configuration consistency gap. No live MCP startup during discovery has been demonstrated. Keep this small and leave M02 rollout separate.

## Dispatch

One Ticket from main containing this plan. Limit four Runs, two successive Workers agy / gemini-helium-high / high then one independent full-range dsh / deepseek-official/deepseek-flash / max review_only, one reserve fix. No substitutions. Early check after Task 1 then continue. Supply final base, SHAs, Run IDs, evidence and fenced HANDOFF report for lead/dsh-discovery. Never call RunPod or GitHub MCP tools in any test, probe or check. Use offline fakes and isolated synthetic homes only. No real vendor launches outside Runs, real patches, credential stores, service changes, new dependencies, pushing, merging or edits outside scope. Stop only processes you started. Follow AGENTS.md test and attribution rules.

## Task 1 · Filter the patch on both discovery routes

Commit: fix(daemon): filter DSH user MCP entries during model discovery

Allowed: bins/polyclaved/src/hub_api/http.rs and bins/polyclaved/src/hub_api/tests.rs.

In profile_models for dsh-cli, reuse polyclave_adapters::render_dsh_patch_yaml_for_profile with no injected host MCP, model or effort. Preserve model/provider configuration. For a present patch, use one private per-invocation snapshot of the source and apply the generated disabling overlay last via ordered --patch arguments before --dump-config. Ensure the bytes inspected are the bytes used. Never modify the original. Use hub.state private scratch, unique names, polyclave_os private file helpers and scoped cleanup on success, errors, timeout and cancellation. Do not log contents or return raw stderr. Keep existing missing-patch behavior. Unreadable or unparsable configuration and preparation failure must not run unfiltered discovery. Return the existing default-only fallback. Retain the discovery timeout, kill-on-drop, other vendors, existing allowlist and profile switching rules.

Update cli_model_discovery_routes_use_fixtures_and_user_patch to require the safer contract. Name it and explain the change in the commit body. Replace the placeholder text with valid synthetic YAML and make the fake check the ordered patches, preserved provider data, disabled synthetic unapproved MCP entry and no injected host. Keep GET /api/profiles and POST /api/sessions/hub/profile, accepted and rejected models, and AGY assertions. Show failure against old production code then success.

## Task 2 · Exercise failure and cleanup through discovery

Commit: test(daemon): cover DSH discovery isolation and failure cleanup

Allowed: bins/polyclaved/src/hub_api/tests.rs only.

Use the real HTTP router and isolated fake executable. Prove invalid YAML leaves no child marker and only default models, valid configuration still works afterwards, absent patch still discovers, and child failure does not expose synthetic secret markers. Verify original bytes unchanged and private scratch removed on success and failure. Cover independent concurrent discovery files or deterministic cancellation with barriers or child events, no sleeps. Keep synthetic data entirely inside temporary test directories. No global env edits in the parent test runner.

## Review and gates

Review both profile callers, actual adapter overlay semantics and order, privacy, error cleanup, changed assertions, and pre-fix failure. Run focused cargo test --locked -p polyclaved --bin polyclaved discovery plus relevant DSH adapter tests, fmt, locked workspace Clippy and tests per AGENTS.md. Separate host-only gaps. Astra runs the independent host gate and exact-head macOS and Windows CI. No UI changes.
