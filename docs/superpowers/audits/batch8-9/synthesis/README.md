# Batch 8→9 audit — cross-model synthesis (8/8 slices)

Status: **8/8 slice summaries complete**. The [cross-slice triage draft](triage.md) and [source mapping](triage.json) group 534 records into 485 review groups. Author decisions are pending. Slice counts overlap.

[First-pass classification and decisions](classification.md) · [All 485 groups](classification-details.md) · [JSON](classification.json). The 480 active groups include 184 awaiting evidence. Five refuted groups are retained for traceability.

| Slice | Status |
|---|---|
| slice-1-docs-autonomy | [Review and proposed fixes](slice-1-docs-autonomy.md) · [JSON](slice-1-docs-autonomy.json) · 48 clusters — 14 P1, 30 P2, 4 Cut candidates. 32 confirmed, 6 partial, 1 pending host verification, 9 P2 unverified. |
| slice-2-hub-gate-scm | [Review and proposed fixes](slice-2-hub-gate-scm.md) · [JSON](slice-2-hub-gate-scm.json) · 71 records including 1 refuted Cut. 2 P0, 31 P1, 26 P2, 11 Cut candidates. 47 confirmed, 19 partial, 4 pending host verification. |
| slice-3-hub-providers | [Review and proposed fixes](slice-3-hub-providers.md) · [JSON](slice-3-hub-providers.json) · 63 records including 1 refuted P1. 3 P0, 18 P1, 25 P2, 16 Cut assessments. 42 confirmed, 17 partial, 3 pending host verification. |
| slice-4-daemon-auth-mesh | [Review and proposed fixes](slice-4-daemon-auth-mesh.md) · [JSON](slice-4-daemon-auth-mesh.json) · 104 records including 1 refuted Cut. 5 P0, 33 P1, 44 P2, 21 Cut assessments. 65 confirmed, 34 partial, 4 pending host verification. |
| slice-5a-core-store-proto | [Review and proposed fixes](slice-5a-core-store-proto.md) · [JSON](slice-5a-core-store-proto.json) · 78 records. 6 P0, 27 P1, 35 P2, 10 Cut assessments. 53 confirmed, 24 partial, 1 pending host verification, 0 refuted. |
| slice-5b-os-adapters | [Review and proposed fixes](slice-5b-os-adapters.md) · [JSON](slice-5b-os-adapters.json) · 55 records. 5 P0, 21 P1, 16 P2, 13 Cut assessments. 25 confirmed, 24 partial, 6 pending host verification, 0 refuted. |
| slice-6-ui-tauri | [Review and proposed fixes](slice-6-ui-tauri.md) · [JSON](slice-6-ui-tauri.json) · 75 records. 1 P0, 21 P1, 35 P2, 16 Cut assessments. 43 confirmed, 28 partial, 2 pending host verification, 2 refuted. |
| slice-7-benchmarks-ai | [Review and proposed fixes](slice-7-benchmarks-ai.md) · [JSON](slice-7-benchmarks-ai.json) · 40 records. 0 P0, 11 P1, 20 P2, 9 Cut assessments. 23 confirmed, 16 partial, 1 pending host verification, 0 refuted. |

After author triage, prepare the four §7.3 ledgers (confirmed defects, cut list, Batch 9 seam map, host-verification / not-reviewed list).

Method follows `docs/superpowers/plans/2026-12-09-batch8-9-full-audit.md` §7.2: clusters keyed by (mechanism, anchor), `agreed-N/5` recorded, severity adjudicated (not by majority), P0/P1/Cut checked against available evidence with unresolved claims explicitly marked at baseline `b33f4cd`.
