# D35 controlled Git delivery · first slice

Implement the read-only preview in D35 §6. The next slice will bind a trusted scan and native candidate push to a fresh preview. No remote writes, credential access, new dependencies or general shell tool in this job.

Ticket budget 4. Use NEXT.md models and attach AGENTS.md dispatch text. Allowed paths are bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/http.rs, bins/polyclaved/src/hub_api/job_branch_tests.rs, bins/polyclaved/src/lead_mcp_tools.rs and bins/polyclaved/src/lead_mcp_tests.rs.

1. `feat(delivery): preview a ticket-owned candidate through the host`. Add an owner-only read endpoint using ticket ID, short lead branch and expected full candidate SHA. Resolve repository from the ticket. Require active ticket, external control, exact local main baseline, safe local lead ref and ticket-owned range using verified_job_branch_commits. Return ticket, source/target refs, resolved SHAs, control epoch, range and missing gates. Report remote state as unknown until separately verified. Never accept caller paths, URLs, credentials or arbitrary refspecs. No authorization to publish is implied.
2. `feat(mcp): expose read-only delivery preview`. Add preview_delivery to mcp-lead, refresh exhaustive inventories and exercise the real MCP handler through the daemon router with disposable repositories. Show valid candidate, moved head, foreign commit, wrong role, invalid ref and mode change. Assert no network Git invocation or ref changes, no raw secrets in results. Demonstrate failure before implementation. Preserve all existing assertions and name changed tests with reasons in commit bodies.

Run AGENTS.md gates and record sandbox limits. Independent review must check scope, admission, caller-controlled inputs and real-path coverage. Host checks and dual-platform CI precede merge. No deployment in this slice.
