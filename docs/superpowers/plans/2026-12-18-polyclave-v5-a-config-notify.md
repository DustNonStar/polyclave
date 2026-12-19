# A-class follow-up group 5b · `a-config-notify`: rebuild incomplete Skill staging, one notification check, recheck credentials on reinstall

**Why (user, 2026-12-18: "写第 5 组清单").** Step 1 of the development order in `NEXT.md`. A-class follow-up group 5 from `docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md` ("优先修复与验收" item 5), second half: R36, S3-C05, R70. The first half is `a-recovery` (`docs/superpowers/plans/2026-12-18-polyclave-v5-a-recovery.md`). Tracking keys and acceptance come from `docs/superpowers/plans/v5/57-tracks.csv` and `57-members.csv` (R36 技能同步, R34 通知投递, R70 配置安装). Line numbers are for main `6300b51`; start from whatever main is when this job is dispatched and locate code by function name.

**Starting point.** The merge reviewer checked each finding against main `6300b51`:
- **R36.** `crates/polyclave-hub/src/evolution/skills.rs` `Projection::check_staging` (~63–87) returns a conflict for any staging file `.polyclave-<sha>.tmp` whose bytes are not exactly the expected text. A write cut short by a crash leaves a shorter file, so every later restart and every new Skill version stops on the same conflict until someone deletes it by hand. `crates/polyclave-store/src/stage4.rs` ~154–160 is the store side of the same publication.
- **S3-C05.** `bins/polyclaved/src/hub_api/http.rs` `upsert_notification_channel` (~2054–2079) checks only the endpoint. The ntfy topic rule in `crates/polyclave-hub/src/notify.rs` `ntfy_target` (~84–102) runs only when sending, so a channel with a bad topic saves fine and then never delivers. `test_notifications` (~2091–2105) stops at the first failing channel (`?` inside the loop), so later channels are never tested and the user cannot see which one failed.
- **R70.** `bins/polyclaved/src/setup.rs` `run` (~501–670) prints "Polyclave entry unchanged" and skips a config when the rendered entry equals the file. It never checks that the token already in that entry is still a live, unrevoked CLI device token with this label. Reinstalling over a revoked or foreign token reports success, and the client then cannot authenticate.

## Dispatch

New Ticket, budget 5 Runs (three Workers, one review, one fix). Workers `agy` / `gemini-helium-high` / `high` (user, 2026-12-18 late). Review `dsh` / `deepseek-official/deepseek-flash` / `max`, `review_only`. Branch `lead/a-config-notify` from the main of that day. Workers run only the tests they add or touch; the host gate runs the rest. Send the early check line after Task 1; post the ready line when the work is done. Every Gemini commit carries the Gemini co-author line from AGENTS.md rule 6. Test fixtures must not contain literal home or user paths; build them at run time. Any Task that adds a store table also classifies it for project deletion (`crates/polyclave-store/src/project_delete.rs` deletes project-scoped rows; `crates/polyclave-store/tests/project_delete.rs` lists it as deleted or kept) — stall-watch and a-recovery both missed this. Never call any RunPod or GitHub MCP tool, and never send a real notification to an outside service: notification tests use a loopback receiver.

### Task 1 · R36 — rebuild an incomplete Skill staging file, report unknown leftovers

Commit: `fix(hub,store): rebuild incomplete Skill staging and report unknown leftovers`

Allowed paths: `crates/polyclave-hub/src/evolution/skills.rs`, `crates/polyclave-hub/src/evolution/**` test modules, `crates/polyclave-store/src/stage4.rs`, `crates/polyclave-store/tests/**`, `crates/polyclave-hub/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. A staging file at the exact name this publication would use is a regular file (not a link), and its bytes are a strict prefix of the expected text. That is an interrupted write by this host: remove it and stage again, during recovery and on the next publication.
2. Any other leftover at that name (different bytes, a link, a directory, a longer file) stays a conflict. It is never deleted. The conflict names the file in a message the user can read in the Skill or evolution status.
3. Publication stays all-or-nothing: after a failure the directory, the database row and the active version chain agree (old version active). User files beside the Skill are never touched.

**Acceptance through the real path.** Through the production Skill publication path in a temporary state directory: crash a publication after part of the staging write (fault injection that writes a prefix and stops), restart, publish again: it succeeds and the new version is active. A foreign file at the staging name stays and is reported, and the old version stays active. The first case fails on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Task 2 · S3-C05 — one notification check for saving and sending, and a self-test that covers every channel

Commit: `fix(hub,daemon): validate notification channels once and test every channel`

Allowed paths: `crates/polyclave-hub/src/notify.rs`, `bins/polyclaved/src/hub_api/http.rs` (notification handlers only) and its test modules, `crates/polyclave-store/src/**` (notification channel upsert only), `crates/polyclave-store/tests/**`, `crates/polyclave-proto/src/**` (additive only), `apps/polyclave-app/ui/src/generated/proto.ts` (generated only), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. One function validates a channel: kind, private endpoint and, for ntfy, the topic and the same-origin target. Saving uses it and rejects a bad channel with `policy_violation` and a message that names the field. Sending uses the same function, and keeps its final check of the target address at send time.
2. The self-test tries every enabled channel and returns one result per channel (id, delivered or the error class). It never stops at the first failure. The overall response says how many were delivered.
3. Existing saved channels that now fail validation are not deleted. They report their error in the self-test and in the channel list.

**Acceptance through the real path.** Through the production HTTP endpoints with a loopback receiver: saving an ntfy channel with an invalid topic is refused. With three enabled channels where the middle one is unreachable, the self-test reports delivered, failed, delivered, and the receiver got two posts. Both fail on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Task 3 · R70 — a reinstall rechecks the token it keeps

Commit: `fix(daemon): recheck the kept CLI token when setup finds the entry unchanged`

Allowed paths: `bins/polyclaved/src/setup.rs`, `bins/polyclaved/tests/setup_preservation.rs`, `bins/polyclaved/tests/**` (new setup tests only), `crates/polyclave-store/src/**` (device token read only), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. When a config already has a Polyclave entry, unchanged or not, setup verifies its token: it exists, is not revoked, is a CLI device and has this label.
2. If that check fails, setup does not say "unchanged". It plans an update that issues a fresh CLI token for this label and rewrites only the Polyclave entry. The same preview, confirmation, backup, ownership and rollback rules apply as for any update. Unknown content in the file is preserved byte for byte.
3. A valid entry stays "unchanged" with no write and no new token. `--dry-run` shows what would happen without writing.

**Acceptance through the real path.** Run the real `polyclaved setup` command against a temporary state directory and temporary Claude and Codex config files. Install, revoke the device, run setup again with `--yes`: the entry gets a fresh token that authenticates and the old one stays revoked. Running setup a third time reports unchanged and writes nothing. The first case fails on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Not in this job

`a-recovery`; the loose gaps; the stall-watch follow-ups; any UI change beyond generated `proto.ts`.
