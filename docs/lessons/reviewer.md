# Reviewer

- Review the exact candidate, its callers and the final change range. Recheck risk after rework. Changes to the target, contract or required seats may invalidate earlier coverage. [Coverage](../superpowers/specs/v5/12-review.md)
- Verify the plan itself. A cleanup rule can lose unique work even when implemented exactly as written. Check the target reference and retained dependencies. [Cleanup evidence](../superpowers/evals/2026-12-08-c1-cleanup-bug.md)
- Separate reproducible defects, untested conditions and accepted risks. Explain impact, likely exposure and recovery. Request another round only when it can change the outcome. [Stopping criteria](../superpowers/specs/v5/23-review-tradeoffs.md)
- Record the real test path and unresolved platform checks. Human acceptance cannot supply missing technical evidence. [Acceptance](../superpowers/specs/v5/18-acceptance.md)
- Future [Fast Track](../superpowers/specs/v5/06-fast-track.md) exemptions apply only to eligible direct edits. Current merge-review duties and exact-head checks still apply.
- Before each code merge, read CI for every platform at the exact head, and `main`'s run after it; a host gate on one OS does not cover the other. [Lesson 54](../LESSONS.md)
