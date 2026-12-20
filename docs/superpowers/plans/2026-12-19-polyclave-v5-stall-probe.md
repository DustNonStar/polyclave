# stall-probe · Bound macOS network inspection and protect listening commands

## Risk decision

Prioritize the two stall-watch findings from the 2026-12-17 archive. A blocked macOS lsof can block the watcher itself and an idle TCP server can become an unintended stop target. Both affect ordinary local developer workflows. Keep the existing four-condition rule, thresholds and user controls. No model-based diagnosis. Retain Windows network observability as an explicit platform gap for M03. Defer SQLite dry-run sidecar prevention and Windows multi-link staging classification to M04: transient SQLite metadata and removing one name of a hard-linked partial staging file have lower demonstrated cost than false stops. Revisit earlier on a reproducible loss or user workflow failure. After this job move to the M02 safety floor.

## Dispatch and ownership

One new Ticket from the main commit containing this plan, limit four Runs. Two successive agy / gemini-helium-high / high Workers, then one dsh / deepseek-official/deepseek-flash / max independent review_only on the full range. One reserve for a necessary fix. No substitutions. Post early check after Task 1 and continue Task 2. Send final SHA, base, Run IDs, tests and fenced HANDOFF report for lead/stall-probe. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic fixtures only, no real vendor launches, credential access, services, new dependencies, push, merge, unrelated edits or polling CI. Stop only processes created by your own tests. Follow AGENTS.md rules on attribution and existing tests.

## Task 1 · Bounded socket observation

Commit: fix(os): bound macOS stall socket inspection and distinguish listeners

Paths: crates/polyclave-os/src/unix.rs and crates/polyclave-os/src/lib.rs only.

Replace the unbounded lsof output wait with bounded observation, or use native descriptor inspection if simpler and reliable. Preserve the cheap no-socket path. Distinguish active traffic, listening TCP, no relevant socket, and inconclusive inspection. Preserve the existing has_active_network_connection semantics and parser controls (listen alone is not active traffic). Do not treat an ordinary non-network socket as proof of active traffic. For subprocess inspection bound output, reads, exit and cleanup, including timeout and child failure. No detached blocked readers. No arbitrary PATH executable when the system probe is missing. Provide a macOS-only interface for Task 2 and leave Windows/Linux production behavior unchanged. Test positive and negative observations, malformed or unavailable results and bounded failure using isolated fakes or native equivalents.

## Task 2 · Safe stop selection and real path

Commit: fix(core): protect idle macOS listeners from stall termination

Paths: crates/polyclave-core/src/stall.rs and crates/polyclave-core/tests/stall_watch.rs. OS paths above only for necessary integration adjustments.

Preserve active network and lock protection. Exclude a listening command from stop targets without exempting unrelated stuck siblings, and never retarget its supervising parent just because the listener was excluded. Unknown socket inspection cannot justify signalling that target. Keep checks bounded across a turn, avoid multiplying full probe deadlines per PID, retain baseline, identity and marker protections, and keep disabled mode unchanged. Do not signal any process outside a synthetic test scope.

Exercise TurnRunner through spawn_supervised with the existing /bin/sh wrapper execing a differently named fake CLI. On macOS use an ephemeral loopback TCP listener held idle beyond the test limit, verify it survives without stuck_command, verify normal cleanup and retain the existing actual stuck-child positive control. Use barriers, process events and bounded deadlines, no fixed sleeps. Deterministically test listener with unrelated stuck sibling, supervisor protection and unknown probe behavior. Do not weaken existing tests. Mark sandbox-only missing evidence explicitly.

## Review

Verify actual callers, timeout and resource cleanup, listener-only versus active semantics, false stops, mixed process trees and unchanged other platforms. Check test failures against the earlier behavior. Run targeted polyclave-os and polyclave-core stall tests, fmt, locked workspace Clippy and tests per AGENTS.md. Host gate and exact-head macOS and Windows CI by Astra.
