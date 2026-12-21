## D35 read-only candidate CI evidence

AGY Helium xhigh delivered 93e68827 (SCM evidence) and 0918c12b (policy). Host early check found a digits-only uppercase base SHA fixture. dd3a7aaf supplies letters and retains the assertion that invalid requests make zero HTTP calls. No existing main tests changed.

### Merge review verdict — Codex, 2026-12-21

APPROVE WITH NITS. AGY Claude Sonnet 5.5 Medium r23e28562 found no blocker. Host gate d35-dd3a7aa passed format, Clippy, 1432 Rust tests including sandbox-blocked loopback cases, generated protocol, TypeScript, build and 46 browser checks. No UI changes. Native CI 50753679760 and privacy 50753679789 passed. Verified fast-forward and all three results by ancestry, closed te4bf5511 at 4/4 and cleaned up merged refs and worktrees. GitHub responses above 2 MiB per page fail closed. This library slice used synthetic HTTP and does not yet expose a daemon endpoint or certify live provider compatibility.
