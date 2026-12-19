use polyclave_store::{Error, Store};

fn store_with_hub() -> (tempfile::TempDir, Store, String) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("hub-replay.db")).unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let (hub, _) = store.project_hub(&repo.to_string_lossy(), "Hub").unwrap();
    (dir, store, hub)
}

fn turn_state(store: &Store, turn_id: i64) -> (String, Option<String>) {
    store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT status, end_reason FROM turns WHERE id=?1",
                [turn_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

fn message_state(store: &Store, msg_id: i64) -> (bool, Option<i64>) {
    store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT queued != 0, turn_id FROM messages WHERE id=?1",
                [msg_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

fn api_event_kinds(store: &Store, turn_id: i64) -> Vec<String> {
    store
        .read(move |db| {
            let mut stmt =
                db.prepare("SELECT kind FROM hub_api_turn_events WHERE turn_id=?1 ORDER BY id")?;
            let rows = stmt
                .query_map([turn_id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .unwrap()
}

fn has_hold(store: &Store, msg_id: i64) -> bool {
    store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM hub_input_holds WHERE message_id=?1)",
                [msg_id],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

#[test]
fn api_request_send_and_tool_call_prevent_requeue_on_live_end() {
    let (_dir, store, hub) = store_with_hub();

    // Recording requires an authorized running turn.
    let m1 = store.hub_enqueue(&hub, "r1", "first").unwrap();
    let t1 = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    assert!(matches!(
        store.hub_record_api_request_send(t1.id),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.hub_record_api_tool_call(t1.id, "c1", "memory_propose"),
        Err(Error::ConflictError)
    ));
    store.hub_authorize(t1.id, None).unwrap();
    // Idempotent request_send recording.
    store.hub_record_api_request_send(t1.id).unwrap();
    store.hub_record_api_request_send(t1.id).unwrap();
    assert_eq!(api_event_kinds(&store, t1.id), vec!["request_send"]);
    assert!(store.hub_turn_has_api_effect(t1.id).unwrap());

    // Even if a caller asks for never_started, the durable send blocks requeue.
    store.hub_end_without_reply(t1.id, "never_started").unwrap();
    assert_eq!(
        turn_state(&store, t1.id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m1.id), (false, Some(t1.id)));
    assert!(has_hold(&store, m1.id));
    assert!(store.hub_idle_sessions().unwrap().is_empty());

    // Tool call alone (without request_send) also blocks requeue.
    let m2 = store.hub_enqueue(&hub, "r2", "second").unwrap();
    let t2 = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    store.hub_authorize(t2.id, None).unwrap();
    store
        .hub_record_api_tool_call(t2.id, "c2", "memory_propose")
        .unwrap();
    assert_eq!(api_event_kinds(&store, t2.id), vec!["tool_call"]);
    store.hub_end_without_reply(t2.id, "never_started").unwrap();
    assert_eq!(
        turn_state(&store, t2.id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m2.id), (false, Some(t2.id)));
    assert!(has_hold(&store, m2.id));

    // An authorized API turn with NO send or tool record requeues on live never_started.
    let m3 = store.hub_enqueue(&hub, "r3", "third").unwrap();
    let t3 = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    store.hub_authorize(t3.id, None).unwrap();
    assert!(!store.hub_turn_has_api_effect(t3.id).unwrap());
    store.hub_end_without_reply(t3.id, "never_started").unwrap();
    assert_eq!(
        turn_state(&store, t3.id),
        ("interrupted".into(), Some("never_started".into()))
    );
    assert_eq!(message_state(&store, m3.id), (true, None));
    assert!(!has_hold(&store, m3.id));
    assert_eq!(store.hub_idle_sessions().unwrap(), vec![hub]);
}

#[test]
fn hub_recover_inputs_applies_real_phase_rule_for_prepared_api_and_cli_turns() {
    let (_dir, store, hub) = store_with_hub();

    // 1. Prepared turn (e.g. DSH refusal before start) with never_started requeues.
    let m_prepared = store.hub_enqueue(&hub, "prep", "retry me").unwrap();
    let t_prepared = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let prepared_id = t_prepared.id;
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [prepared_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, prepared_id),
        ("interrupted".into(), Some("never_started".into()))
    );
    assert_eq!(message_state(&store, m_prepared.id), (true, None));
    assert!(!has_hold(&store, m_prepared.id));

    // Re-claim and mark as CLI authorized (os_proc_id present) with no release/hold/ack:
    // absent release marker still allows requeue.
    let t_cli = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    assert_ne!(t_cli.id, prepared_id);
    assert_eq!(t_cli.input.id, m_prepared.id);
    store
        .hub_authorize(t_cli.id, Some((4242, "boot-start".into())))
        .unwrap();
    let cli_id = t_cli.id;
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [cli_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, cli_id),
        ("interrupted".into(), Some("never_started".into()))
    );
    assert_eq!(message_state(&store, m_prepared.id), (true, None));

    // Re-claim and record an API send, then simulate crash recovery with end_reason='never_started':
    // recovery must flip end_reason to 'host_lost' and hold the input.
    let t_api = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    assert_eq!(t_api.input.id, m_prepared.id);
    store.hub_authorize(t_api.id, None).unwrap();
    store.hub_record_api_request_send(t_api.id).unwrap();
    let api_id = t_api.id;
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [api_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, api_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_prepared.id), (false, Some(api_id)));
    assert!(has_hold(&store, m_prepared.id));
    assert!(store.hub_idle_sessions().unwrap().is_empty());

    // A recovered turn with durable tool_call and no request_send also becomes host_lost.
    let m_tool = store.hub_enqueue(&hub, "tool", "do not repeat").unwrap();
    let t_tool = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    store.hub_authorize(t_tool.id, None).unwrap();
    store
        .hub_record_api_tool_call(t_tool.id, "call-1", "memory_propose")
        .unwrap();
    let tool_id = t_tool.id;
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [tool_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, tool_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_tool.id), (false, Some(tool_id)));
    assert!(has_hold(&store, m_tool.id));
}

#[test]
fn hub_recover_inputs_requeues_tracked_api_pre_send_and_keeps_legacy_conservative() {
    let (_dir, store, hub) = store_with_hub();

    // 1. New tracked API turn (hub_authorize_api) crashed before any send, tool,
    // receipt, or hold: recovery requeues it as never_started.
    let m_tracked = store.hub_enqueue(&hub, "tracked", "safe to retry").unwrap();
    let t_tracked = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let tracked_id = t_tracked.id;
    store.hub_authorize_api(tracked_id).unwrap();
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [tracked_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, tracked_id),
        ("interrupted".into(), Some("never_started".into()))
    );
    assert_eq!(message_state(&store, m_tracked.id), (true, None));
    assert!(!has_hold(&store, m_tracked.id));
    assert_eq!(store.hub_idle_sessions().unwrap(), vec![hub.clone()]);

    // 2. Tracked API turn with a recorded request_send still flips to host_lost.
    let t_sent = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    assert_eq!(t_sent.input.id, m_tracked.id);
    let sent_id = t_sent.id;
    store.hub_authorize_api(sent_id).unwrap();
    store.hub_record_api_request_send(sent_id).unwrap();
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [sent_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, sent_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_tracked.id), (false, Some(sent_id)));
    assert!(has_hold(&store, m_tracked.id));

    // 3. Tracked API turn with a recorded tool_call (no request_send) flips to host_lost.
    let m_tool = store.hub_enqueue(&hub, "tracked-tool", "ran tool").unwrap();
    let t_tool = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let tool_id = t_tool.id;
    store.hub_authorize_api(tool_id).unwrap();
    store
        .hub_record_api_tool_call(tool_id, "call-t", "memory_propose")
        .unwrap();
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [tool_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, tool_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_tool.id), (false, Some(tool_id)));
    assert!(has_hold(&store, m_tool.id));

    // 4. Tracked API turn with a native receipt (hub_thread_ack) flips to host_lost.
    let m_ack = store.hub_enqueue(&hub, "tracked-ack", "acked").unwrap();
    let t_ack = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let ack_id = t_ack.id;
    let ack_profile = t_ack.profile.clone();
    let ack_session = hub.clone();
    store.hub_authorize_api(ack_id).unwrap();
    store
        .write(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO hub_provider_threads(session_id, profile_id, agent_thread_id, last_synced_msg_id, updated_at) VALUES(?1,?2,'thread-ack',0,'now')",
                rusqlite::params![ack_session, ack_profile],
            )?;
            db.execute(
                "INSERT INTO hub_thread_ack(session_id, profile_id, message_id) VALUES(?1,?2,?3)",
                rusqlite::params![ack_session, ack_profile, m_ack.id],
            )?;
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [ack_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, ack_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_ack.id), (false, Some(ack_id)));
    assert!(has_hold(&store, m_ack.id));

    // 5. Tracked API turn with an unsettled hold (hub_input_holds) flips to host_lost.
    let m_hold = store.hub_enqueue(&hub, "tracked-hold", "held").unwrap();
    let t_hold = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let hold_id = t_hold.id;
    store.hub_authorize_api(hold_id).unwrap();
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO hub_input_holds(message_id, delivery) VALUES(?1,'unknown')",
                [m_hold.id],
            )?;
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [hold_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, hold_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_hold.id), (false, Some(hold_id)));
    assert!(has_hold(&store, m_hold.id));

    // 6. Legacy/untracked authorized turn (api_effect_tracked=0, os_proc_id IS NULL)
    // stays conservative: recovery flips never_started to host_lost and holds input.
    let m_legacy = store.hub_enqueue(&hub, "legacy", "unknown state").unwrap();
    let t_legacy = store.hub_claim(&hub, "host", "boot").unwrap().unwrap();
    let legacy_id = t_legacy.id;
    store.hub_authorize(legacy_id, None).unwrap();
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET status='interrupted', end_reason='never_started', mcp_revoked=1 WHERE id=?1",
                [legacy_id],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_recover_inputs().unwrap();
    assert_eq!(
        turn_state(&store, legacy_id),
        ("interrupted".into(), Some("host_lost".into()))
    );
    assert_eq!(message_state(&store, m_legacy.id), (false, Some(legacy_id)));
    assert!(has_hold(&store, m_legacy.id));
    assert!(store.hub_idle_sessions().unwrap().is_empty());
}
