//! Multi-model blind-review council engine with checkpoint replay and escalation.
use crate::{
    provider::{ChatMessage, HubModelProvider, HubRequest, ProviderEvent, Role},
    Error, Result,
};
use futures_util::future::join_all;
use polyclave_proto::{
    CouncilDto, CouncilLevel, CouncilProposalDto, CouncilStatus, PlanningPreference,
    ProposalPayload, ReasoningEffort, ReviewMode, Vendor,
};
use polyclave_store::{NewCouncil, NewProposal, Store};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const BLIND_LABELS: &[&str] = &["方案甲", "方案乙", "方案丙", "方案丁", "方案戊"];
const MAX_SCHEMA_RETRIES: usize = 2;

#[derive(Clone)]
pub struct CouncilParticipant {
    pub reasoning_effort: Option<ReasoningEffort>,
    pub vendor: Vendor,
    pub model: String,
    pub profile: Option<SeatProfile>,
    pub provider: Arc<dyn HubModelProvider>,
}

#[derive(Clone)]
pub struct StartCouncilRequest {
    pub review_mode: Option<ReviewMode>,
    pub council_id: Option<String>,
    pub hub_session_id: Option<String>,
    pub ticket_id: Option<String>,
    pub repo_cwd: String,
    pub level: Option<CouncilLevel>,
    pub preference: PlanningPreference,
    pub prompt: String,
    pub participants: Vec<CouncilParticipant>,
}

fn map_store_err(err: polyclave_store::Error) -> Error {
    match err {
        polyclave_store::Error::ConflictError | polyclave_store::Error::BudgetExceededError => {
            Error::Policy
        }
        polyclave_store::Error::Invalid(_) | polyclave_store::Error::NotFound => Error::Policy,
        _ => Error::Store,
    }
}

fn vendor_slug(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Codex => "codex",
        Vendor::Claude => "claude",
        Vendor::Agy => "agy",
        Vendor::Dsh => "dsh",
        Vendor::Mcode => "mcode",
    }
}

mod replay;
pub use replay::{
    current_resume_seat_plan, CouncilOptions, FrozenSeat, ResumeSeatPlan, SeatProfile,
};
use replay::{Plan, Reservation};

fn assign_blind_labels(council_id: &str, count: usize) -> Vec<String> {
    let mut labels: Vec<String> = (0..count)
        .map(|i| {
            BLIND_LABELS
                .get(i)
                .map(|s| (*s).to_owned())
                .unwrap_or_else(|| format!("方案{}", i + 1))
        })
        .collect();
    if labels.len() <= 1 {
        return labels;
    }
    let digest = Sha256::digest(council_id.as_bytes());
    for i in (1..labels.len()).rev() {
        let byte = digest[i % digest.len()] as usize;
        let j = byte % (i + 1);
        labels.swap(i, j);
    }
    labels
}

fn parse_proposal_payload(raw: &str) -> std::result::Result<ProposalPayload, String> {
    let val = crate::pr_gate::extract_last_json_object(raw, |map| {
        map.contains_key("summary") && map.contains_key("approach")
    })
    .or_else(|| crate::pr_gate::extract_last_json_object(raw, |_| true))
    .ok_or_else(|| match serde_json::from_str::<Value>(raw.trim()) {
        Ok(_) => "invalid JSON: expected JSON object".to_owned(),
        Err(err) => format!("invalid JSON: {err}"),
    })?;
    let payload: ProposalPayload =
        serde_json::from_value(val).map_err(|e| format!("schema mismatch: {e}"))?;
    if payload.summary.trim().is_empty() || payload.approach.trim().is_empty() {
        return Err("summary and approach must be non-empty".to_owned());
    }
    Ok(payload)
}

fn system_prompt() -> &'static str {
    "You are an independent technical planner participating in a blind architecture council. \
Respond ONLY with a valid JSON object matching this exact schema (no markdown commentary): \
{\"summary\": string, \"approach\": string, \"touched_paths\": string[], \
\"public_interface_changes\": bool, \"new_dependencies\": string[], \
\"security_sensitive\": bool, \"beyond_request\": bool, \"open_questions\": string[], \
\"pros\": string[], \"cons\": string[]}. \
Do not mention your vendor or model name anywhere in the JSON."
}

async fn run_isolated_participant(
    participant: &CouncilParticipant,
    repo_cwd: &str,
    level: CouncilLevel,
    prompt: &str,
) -> std::result::Result<ProposalPayload, String> {
    let user_msg = format!("Council level: {level:?}\nRepository: {repo_cwd}\n\nTask:\n{prompt}");
    let mut messages = vec![
        ChatMessage::text(Role::System, system_prompt()),
        ChatMessage::text(Role::User, user_msg),
    ];

    let mut last_err = String::new();
    for attempt in 0..=MAX_SCHEMA_RETRIES {
        let (tx, _rx) = tokio::sync::broadcast::channel::<ProviderEvent>(32);
        let req = HubRequest {
            model: participant.model.clone(),
            reasoning_effort: participant.reasoning_effort,
            messages: messages.clone(),
            tools: Vec::new(),
        };
        let reply = participant
            .provider
            .complete(req, tx)
            .await
            .map_err(|e| format!("provider error on attempt {}: {e}", attempt + 1))?;

        match parse_proposal_payload(&reply.text) {
            Ok(payload) => return Ok(payload),
            Err(err) => {
                last_err = err.clone();
                if attempt < MAX_SCHEMA_RETRIES {
                    messages.push(ChatMessage::text(Role::Assistant, reply.text));
                    messages.push(ChatMessage::text(
                        Role::User,
                        format!(
                            "Your previous response failed ProposalPayload schema validation ({err}). \
Please output ONLY valid JSON matching the required ProposalPayload schema."
                        ),
                    ));
                }
            }
        }
    }
    Err(format!(
        "failed ProposalPayload validation after {} attempts: {last_err}",
        MAX_SCHEMA_RETRIES + 1
    ))
}

/// Evaluates whether a council requires user escalation based on its level and
/// the collected blind proposals.
pub fn evaluate_escalations(level: CouncilLevel, proposals: &[CouncilProposalDto]) -> Vec<String> {
    let mut reasons = Vec::new();
    if level == CouncilLevel::Direction {
        reasons.push("direction-level council requires user decision".to_owned());
    }
    if proposals.len() >= 2 {
        let min_paths = proposals
            .iter()
            .map(|p| p.payload.touched_paths.len())
            .min()
            .unwrap_or(0);
        let max_paths = proposals
            .iter()
            .map(|p| p.payload.touched_paths.len())
            .max()
            .unwrap_or(0);
        if max_paths > min_paths.saturating_mul(3) {
            reasons.push(format!(
                "touched_paths count delta exceeds 3x across proposals (min={min_paths}, max={max_paths})"
            ));
        }
    }
    for prop in proposals {
        if prop.payload.security_sensitive {
            reasons.push(format!("{} flagged security_sensitive", prop.label));
        }
        if prop
            .payload
            .touched_paths
            .iter()
            .any(|p| p == ".github" || p.starts_with(".github/") || p.contains("/.github/"))
        {
            reasons.push(format!(
                "{} touches .github/ workflows or config",
                prop.label
            ));
        }
        if prop.payload.public_interface_changes {
            reasons.push(format!(
                "{} introduces public_interface_changes",
                prop.label
            ));
        }
        if !prop.payload.open_questions.is_empty() {
            reasons.push(format!(
                "{} has {} open question(s)",
                prop.label,
                prop.payload.open_questions.len()
            ));
        }
        if prop.payload.beyond_request {
            reasons.push(format!("{} flagged beyond_request", prop.label));
        }
    }
    reasons
}

fn select_by_preference(
    preference: PlanningPreference,
    proposals: &[CouncilProposalDto],
) -> Option<String> {
    proposals
        .iter()
        .min_by(|a, b| {
            let key_a = preference_key(preference, a);
            let key_b = preference_key(preference, b);
            key_a.cmp(&key_b).then_with(|| a.label.cmp(&b.label))
        })
        .map(|p| p.label.clone())
}

fn preference_key(
    preference: PlanningPreference,
    prop: &CouncilProposalDto,
) -> (usize, usize, usize) {
    let paths = prop.payload.touched_paths.len();
    let deps = prop.payload.new_dependencies.len();
    let cons = prop.payload.cons.len();
    let pros = prop.payload.pros.len();
    match preference {
        PlanningPreference::Conservative => (paths + deps * 3, cons, usize::MAX - pros),
        PlanningPreference::Thorough => (cons + deps, usize::MAX - pros, usize::MAX - paths),
        PlanningPreference::Balanced => (paths + deps * 2 + cons, usize::MAX - pros, 0),
    }
}

fn format_blind_summary(council: &CouncilDto) -> String {
    let mut out = format!(
        "Council {} requires user decision ({:?}).\nEscalation reasons: {}\n\nProposals:",
        council.id,
        council.level,
        if council.escalation_reasons.is_empty() {
            "none".to_owned()
        } else {
            council.escalation_reasons.join("; ")
        }
    );
    for p in &council.proposals {
        out.push_str(&format!(
            "\n- {}: {} (touched_paths: {})",
            p.label,
            p.payload.summary,
            p.payload.touched_paths.len()
        ));
    }
    out
}

/// Starts (or resumes from checkpoints) a blind multi-model council.
pub async fn start_council(store: &Store, req: StartCouncilRequest) -> Result<CouncilDto> {
    if req.prompt.trim().is_empty()
        || req.repo_cwd.trim().is_empty()
        || store.pause_state().map_err(map_store_err)?.paused
    {
        return Err(Error::Policy);
    }
    let (council, plan, _reservation) = if let Some(id) = &req.council_id {
        let reservation = Reservation::acquire(store, id)?;
        let (current, plan) = Plan::load(
            store,
            id,
            &req.repo_cwd,
            req.hub_session_id.as_deref(),
            req.ticket_id.as_deref(),
        )?;
        let Some(plan) = plan else {
            return Ok(current);
        };
        plan.verify(&current, &req)?;
        (current, plan, reservation)
    } else {
        let (current, plan) = Plan::create(store, &req)?;
        let reservation = Reservation::acquire(store, &current.id)?;
        (current, plan, reservation)
    };
    let level = council.level;
    let (current, failure_reasons) = plan.collect(store, council, &req.participants).await?;
    if current.proposals.is_empty() {
        return store
            .update_council_status(&current.id, CouncilStatus::Failed, Some(failure_reasons))
            .map_err(map_store_err);
    }
    let mut escalation_reasons = evaluate_escalations(level, &current.proposals);
    escalation_reasons.extend(failure_reasons);

    if level == CouncilLevel::Direction || !escalation_reasons.is_empty() {
        let awaiting = store
            .update_council_status(
                &current.id,
                CouncilStatus::AwaitingUser,
                Some(escalation_reasons),
            )
            .map_err(map_store_err)?;
        if let Some(hub_id) = req.hub_session_id {
            let intent = format!("council:{}:awaiting", awaiting.id);
            let _ = store.hub_enqueue(&hub_id, &intent, &format_blind_summary(&awaiting));
        }
        return Ok(awaiting);
    }

    let chosen = select_by_preference(plan.preference, &current.proposals).ok_or(Error::Policy)?;
    let note = format!("auto-selected via {:?} preference", plan.preference);
    store
        .resolve_council(&current.id, &chosen, Some(note))
        .map_err(map_store_err)
}

/// Records the user's chosen blind proposal label, transitions to `Decided`,
/// and reveals vendor/model attribution.
pub fn resolve_council(
    store: &Store,
    council_id: &str,
    chosen_label: &str,
    decision_note: Option<String>,
) -> Result<CouncilDto> {
    store
        .resolve_council(council_id, chosen_label, decision_note)
        .map_err(map_store_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{HubReply, ProviderFuture};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct ScriptedProvider {
        responses: Mutex<VecDeque<String>>,
        calls: AtomicUsize,
        seen_prompts: Mutex<Vec<String>>,
    }

    impl ScriptedProvider {
        fn new(responses: Vec<&str>) -> Arc<Self> {
            Arc::new(Self {
                responses: Mutex::new(responses.into_iter().map(str::to_owned).collect()),
                calls: AtomicUsize::new(0),
                seen_prompts: Mutex::new(Vec::new()),
            })
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl HubModelProvider for ScriptedProvider {
        fn complete(
            &self,
            request: HubRequest,
            _events: tokio::sync::broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                let joined = request
                    .messages
                    .iter()
                    .map(|m| m.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.seen_prompts.lock().unwrap().push(joined);
                let text = self
                    .responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| "{}".to_owned());
                Ok(HubReply {
                    text,
                    ..Default::default()
                })
            })
        }
    }

    fn setup_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger")).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','test','codex_cli','[]','now');
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','hub','hub','/tmp/repo','p','test','now');",
                )?;
                Ok(())
            })
            .unwrap();
        (dir, store)
    }

    fn valid_payload_json(summary: &str, paths: &[&str]) -> String {
        serde_json::json!({
            "summary": summary,
            "approach": format!("Approach for {summary}"),
            "touched_paths": paths,
            "public_interface_changes": false,
            "new_dependencies": [],
            "security_sensitive": false,
            "beyond_request": false,
            "open_questions": [],
            "pros": ["clean"],
            "cons": []
        })
        .to_string()
    }

    fn scoped_request(provider: Arc<dyn HubModelProvider>) -> StartCouncilRequest {
        StartCouncilRequest {
            review_mode: None,
            council_id: None,
            hub_session_id: Some("hub".into()),
            ticket_id: None,
            repo_cwd: "/tmp/repo".into(),
            level: None,
            preference: PlanningPreference::Balanced,
            prompt: "Original task".into(),
            participants: vec![CouncilParticipant {
                reasoning_effort: Some(ReasoningEffort::High),
                vendor: Vendor::Codex,
                model: "test-model".into(),
                profile: None,
                provider,
            }],
        }
    }

    #[tokio::test]
    async fn council_scope_binds_ticket_including_absence_and_checks_live_hub() {
        let (_dir, store) = setup_store();
        store.write(|db| {
            db.execute_batch(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('one','hub','/tmp/repo','a','{}','explicit_user','active','now','now'),
                       ('two','hub','/tmp/repo','b','{}','explicit_user','active','now','now');
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('manager','other','manager','/tmp/repo','p','test','now');"
            )?;
            Ok(())
        }).unwrap();
        let provider = ScriptedProvider::new(vec![
            &valid_payload_json("Bound", &["a"]),
            &valid_payload_json("Unbound", &["b"]),
        ]);
        for ticket in [Some("one"), None] {
            let mut req = scoped_request(provider.clone());
            req.ticket_id = ticket.map(str::to_owned);
            let current = start_council(&store, req.clone()).await.unwrap();
            req.council_id = Some(current.id.clone());
            assert_eq!(start_council(&store, req.clone()).await.unwrap(), current);
            for wrong in [Some("two"), None, Some("one")] {
                if wrong != ticket {
                    let mut other = req.clone();
                    other.ticket_id = wrong.map(str::to_owned);
                    assert!(matches!(
                        start_council(&store, other).await,
                        Err(Error::Policy)
                    ));
                }
            }
            req.hub_session_id = Some("manager".into());
            assert!(matches!(
                start_council(&store, req).await,
                Err(Error::Policy)
            ));
        }
        assert_eq!(provider.call_count(), 2);
    }

    #[tokio::test]
    async fn council_scope_rejects_replaced_project_even_at_the_same_path() {
        let (_dir, store) = setup_store();
        let provider = ScriptedProvider::new(vec![&valid_payload_json("Archive", &[])]);
        let mut req = scoped_request(provider.clone());
        let old = start_council(&store, req.clone()).await.unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "UPDATE sessions SET repo_cwd='/tmp/moved' WHERE id='hub';
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('replacement','new','hub','/tmp/repo','p','test','now');",
                )?;
                Ok(())
            })
            .unwrap();
        req.council_id = Some(old.id.clone());
        for session in [Some("hub"), Some("replacement"), None] {
            req.hub_session_id = session.map(str::to_owned);
            assert!(matches!(
                start_council(&store, req.clone()).await,
                Err(Error::Policy)
            ));
        }
        assert_eq!(provider.call_count(), 1);
        assert_eq!(store.council(&old.id).unwrap(), old);
    }

    #[tokio::test]
    async fn council_scope_rejects_foreign_running_id_without_dispatch_or_writes() {
        let (_dir, store) = setup_store();
        let foreign = store
            .create_council(NewCouncil {
                ticket_id: None,
                repo_cwd: "/tmp/elsewhere".into(),
                level: CouncilLevel::Direction,
                preference: PlanningPreference::Balanced,
                prompt: "Original task".into(),
            })
            .unwrap();
        let provider = ScriptedProvider::new(vec![&valid_payload_json("Wrong", &[])]);
        let mut req = scoped_request(provider.clone());
        req.council_id = Some(foreign.id.clone());
        let result = start_council(&store, req).await;
        assert_eq!(provider.call_count(), 0);
        assert!(matches!(result, Err(Error::Policy)));
        assert_eq!(store.council(&foreign.id).unwrap(), foreign);
    }

    #[tokio::test]
    async fn blind_stripping_direction_never_auto_decides_and_resolve_reveals_attribution() {
        let (_dir, store) = setup_store();
        let p1 = ScriptedProvider::new(vec![&valid_payload_json("Plan A", &["src/a.rs"])]);
        let p2 = ScriptedProvider::new(vec![&valid_payload_json("Plan B", &["src/b.rs"])]);
        let p3 = ScriptedProvider::new(vec![&valid_payload_json("Plan C", &["src/c.rs"])]);

        let council = start_council(
            &store,
            StartCouncilRequest {
                review_mode: None,
                council_id: None,
                hub_session_id: Some("hub".into()),
                ticket_id: None,
                repo_cwd: "/tmp/repo".into(),
                level: None, // defaults to Direction
                preference: PlanningPreference::Balanced,
                prompt: "Design feature X".into(),
                participants: vec![
                    CouncilParticipant {
                        reasoning_effort: None,
                        vendor: Vendor::Codex,
                        model: "gpt-5.3-codex".into(),
                        profile: None,
                        provider: p1.clone(),
                    },
                    CouncilParticipant {
                        reasoning_effort: None,
                        vendor: Vendor::Claude,
                        model: "claude-sonnet-4-6".into(),
                        profile: None,
                        provider: p2.clone(),
                    },
                    CouncilParticipant {
                        reasoning_effort: None,
                        vendor: Vendor::Dsh,
                        model: "deepseek-reasoner".into(),
                        profile: None,
                        provider: p3.clone(),
                    },
                ],
            },
        )
        .await
        .unwrap();

        assert_eq!(council.level, CouncilLevel::Direction);
        assert_eq!(council.status, CouncilStatus::AwaitingUser);
        assert_eq!(council.proposals.len(), 3);
        for prop in &council.proposals {
            assert!(prop.label.starts_with("方案"));
            assert_eq!(prop.vendor, None);
            assert_eq!(prop.model, None);
        }

        // Verify isolation: p2 never saw p1's output
        assert!(!p2.seen_prompts.lock().unwrap()[0].contains("Plan A"));

        // Hub inbox received blind summary without vendor/model names
        let changes = store.changes(None).unwrap();
        let polyclave_store::Changes::Events(events) = changes else {
            panic!("expected events");
        };
        let msg_payloads: Vec<String> = events
            .iter()
            .filter(|e| e.topic == polyclave_proto::ChangeTopic::Message)
            .map(|e| e.payload.to_string())
            .collect();
        assert!(!msg_payloads.is_empty());
        let joined_msgs = msg_payloads.join("\n");
        assert!(!joined_msgs.contains("gpt-5.3-codex"));
        assert!(!joined_msgs.contains("claude-sonnet-4-6"));
        assert!(!joined_msgs.contains("deepseek-reasoner"));

        // Resolve reveals vendor/model
        let chosen = council.proposals[0].label.clone();
        let decided =
            resolve_council(&store, &council.id, &chosen, Some("ship it".into())).unwrap();
        assert_eq!(decided.status, CouncilStatus::Decided);
        assert_eq!(decided.chosen_label.as_deref(), Some(chosen.as_str()));
        for prop in &decided.proposals {
            assert!(prop.vendor.is_some());
            assert!(prop.model.is_some());
        }
    }

    struct BlockAt {
        wait_on: usize,
        calls: AtomicUsize,
    }

    impl HubModelProvider for BlockAt {
        fn complete(
            &self,
            _request: HubRequest,
            _events: tokio::sync::broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            Box::pin(async move {
                let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                if call == self.wait_on {
                    std::future::pending::<()>().await;
                }
                Ok(HubReply {
                    text: valid_payload_json("First round", &["one"]),
                    ..Default::default()
                })
            })
        }
    }

    async fn interrupt(store: &Store, req: &mut StartCouncilRequest, wait_on: usize) {
        let blocked = Arc::new(BlockAt {
            wait_on,
            calls: AtomicUsize::new(0),
        });
        let mut initial = req.clone();
        initial.participants.last_mut().unwrap().provider = blocked.clone();
        let mut run = Box::pin(start_council(store, initial));
        assert!(futures_util::poll!(&mut run).is_pending());
        assert_eq!(blocked.calls.load(Ordering::SeqCst), wait_on);
        req.council_id = Some(store.list_councils().unwrap()[0].id.clone());
    }

    #[tokio::test]
    async fn council_resume_freezes_all_inputs_and_skips_ambiguous_history() {
        let (dir, store) = setup_store();
        let provider = ScriptedProvider::new(vec![&valid_payload_json("Resume", &["a"])]);
        let mut req = scoped_request(provider.clone());
        req.preference = PlanningPreference::Thorough;
        interrupt(&store, &mut req, 1).await;
        let before = store.list_councils().unwrap();
        drop(store);
        let store = Store::open(dir.path().join("ledger")).unwrap();
        for n in 0..8 {
            let mut changed = req.clone();
            match n {
                0 => changed.prompt.push('!'),
                1 => changed.level = Some(CouncilLevel::Detail),
                2 => changed.preference = PlanningPreference::Conservative,
                3 => changed.review_mode = Some(ReviewMode::MilestoneCrossReview),
                4 => changed.participants[0].model.push('!'),
                5 => changed.participants[0].vendor = Vendor::Claude,
                6 => changed.participants[0].reasoning_effort = Some(ReasoningEffort::Max),
                _ => changed.participants.push(req.participants[0].clone()),
            }
            assert!(start_council(&store, changed).await.is_err(), "input {n}");
        }
        assert_eq!(provider.call_count(), 0);
        assert_eq!(store.list_councils().unwrap(), before);
        let finished = start_council(&store, req.clone()).await.unwrap();
        assert_eq!(finished.status, CouncilStatus::AwaitingUser);
        assert_eq!(finished.prompt, "Original task");
        assert_eq!(provider.call_count(), 1);
        let old = store
            .create_council(NewCouncil {
                ticket_id: None,
                repo_cwd: req.repo_cwd.clone(),
                level: CouncilLevel::Direction,
                preference: req.preference,
                prompt: req.prompt.clone(),
            })
            .unwrap();
        req.council_id = Some(old.id.clone());
        assert!(start_council(&store, req.clone()).await.is_err());
        assert_eq!(store.council(&old.id).unwrap(), old);
        let archived = store
            .update_council_status(&old.id, CouncilStatus::Cancelled, None)
            .unwrap();
        assert_eq!(start_council(&store, req).await.unwrap(), archived);
        assert_eq!(provider.call_count(), 1);
    }

    #[tokio::test]
    async fn council_legacy_upgrade_preserves_history_without_inventing_execution_evidence() {
        let (dir, store) = setup_store();
        // Recreate the previous schema only in this test's temporary ledger.
        store.write(|db| {
            db.execute_batch(
                "ALTER TABLE councils DROP COLUMN execution_json;
                 ALTER TABLE councils DROP COLUMN owner_hub_id;
                 INSERT INTO councils(id,repo_cwd,level,status,prompt,preference,created_at)
                 VALUES ('past','/tmp/repo','detail','cancelled','Old topic','balanced','now'),
                        ('interrupted','/tmp/repo','detail','running','Old topic','balanced','now');"
            )?;
            Ok(())
        }).unwrap();
        drop(store);
        let provider = ScriptedProvider::new(vec![]);
        for _ in 0..2 {
            let store = Store::open(dir.path().join("ledger")).unwrap();
            let mut req = scoped_request(provider.clone());
            req.prompt = "Old topic".into();
            req.council_id = Some("past".into());
            let history = start_council(&store, req.clone()).await.unwrap();
            assert_eq!(history.status, CouncilStatus::Cancelled);
            assert_eq!(history.prompt, "Old topic");
            req.council_id = Some("interrupted".into());
            assert!(matches!(
                start_council(&store, req).await,
                Err(Error::Refused(_))
            ));
            let old = store.council("interrupted").unwrap();
            assert_eq!(old.status, CouncilStatus::Running);
            assert_eq!(old.prompt, "Old topic");
        }
        assert_eq!(provider.call_count(), 0);
    }

    #[tokio::test]
    async fn council_resume_cross_phase_never_reproposes_failed_seats() {
        let (dir, store) = setup_store();
        let first = ScriptedProvider::new(vec![
            "bad",
            "bad",
            "bad",
            &valid_payload_json("Critique", &["b"]),
        ]);
        let other = ScriptedProvider::new(vec![&valid_payload_json("Revision", &["a"])]);
        let mut req = scoped_request(first.clone());
        req.review_mode = Some(ReviewMode::MilestoneCrossReview);
        req.participants.push(CouncilParticipant {
            reasoning_effort: Some(ReasoningEffort::Low),
            vendor: Vendor::Claude,
            model: "model-two".into(),
            profile: None,
            provider: other.clone(),
        });
        interrupt(&store, &mut req, 2).await;
        assert_eq!(first.call_count(), 4);
        drop(store);
        let store = Store::open(dir.path().join("ledger")).unwrap();
        let current = start_council(&store, req).await.unwrap();
        assert_eq!(first.call_count(), 4);
        assert_eq!(other.call_count(), 1);
        assert!(other.seen_prompts.lock().unwrap()[0].contains("First round"));
        assert_eq!(current.proposals.len(), 1);
        assert_eq!(current.proposals[0].payload.summary, "Revision");
        assert!(current
            .escalation_reasons
            .iter()
            .any(|r| r.contains("validation")));
    }

    #[tokio::test]
    async fn council_resume_preflights_every_versioned_checkpoint_before_missing_siblings() {
        for (phase, call) in [("proposal", 1), ("cross_review", 2)] {
            let (_dir, store) = setup_store();
            let first = ScriptedProvider::new(vec![
                &valid_payload_json("First", &["a"]),
                &valid_payload_json("Critique", &["a"]),
            ]);
            let missing = ScriptedProvider::new(vec![&valid_payload_json("Missing", &[])]);
            let mut req = scoped_request(first.clone());
            req.review_mode = Some(ReviewMode::MilestoneCrossReview);
            req.participants.push(CouncilParticipant {
                vendor: Vendor::Claude,
                model: "model-two".into(),
                reasoning_effort: None,
                profile: None,
                provider: missing.clone(),
            });
            interrupt(&store, &mut req, call).await;
            let id = req.council_id.as_deref().unwrap();
            let steps = store.council_steps(id).unwrap();
            let key = format!("{phase}:0:codex:test-model");
            assert!(steps[&key].input_hash.starts_with("v1:"));
            if phase == "cross_review" {
                assert_ne!(
                    steps[&key].input_hash,
                    steps["proposal:0:codex:test-model"].input_hash
                );
            }
            let before = store.council(id).unwrap();
            store
                .write(move |db| {
                    assert_eq!(
                        db.execute(
                            "UPDATE council_checkpoints SET input_hash='old' WHERE step_key=?1",
                            [key]
                        )?,
                        1
                    );
                    Ok(())
                })
                .unwrap();
            assert!(start_council(&store, req.clone()).await.is_err());
            assert_eq!(first.call_count(), call);
            assert_eq!(missing.call_count(), 0);
            assert_eq!(store.council(id).unwrap(), before);
        }
    }

    #[tokio::test]
    async fn checkpoint_replay_skips_completed_providers_and_retries_schema_errors() {
        let (_dir, store) = setup_store();
        let p1 = ScriptedProvider::new(vec![
            "not valid json",
            "{\"summary\": \"\" }",
            &valid_payload_json("Recovered after 2 retries", &["src/lib.rs"]),
        ]);
        let p2 = ScriptedProvider::new(vec![&valid_payload_json("Direct", &["src/main.rs"])]);

        // Interrupt a real fan-out after the second seat has checkpointed.
        // The pre-upgrade hand-built row had no immutable execution evidence.
        let recorded = ScriptedProvider::new(vec![&valid_payload_json(
            "From checkpoint",
            &["src/main.rs"],
        )]);
        let blocked = Arc::new(BlockAt {
            wait_on: 1,
            calls: AtomicUsize::new(0),
        });
        let mut req = StartCouncilRequest {
            review_mode: None,
            council_id: None,
            hub_session_id: None,
            ticket_id: None,
            repo_cwd: "/tmp/repo".into(),
            level: Some(CouncilLevel::Detail),
            preference: PlanningPreference::Conservative,
            prompt: "Implement Y".into(),
            participants: vec![
                CouncilParticipant {
                    reasoning_effort: None,
                    vendor: Vendor::Codex,
                    model: "gpt-5".into(),
                    profile: None,
                    provider: blocked.clone(),
                },
                CouncilParticipant {
                    reasoning_effort: None,
                    vendor: Vendor::Claude,
                    model: "claude-opus".into(),
                    profile: None,
                    provider: recorded.clone(),
                },
            ],
        };
        let mut initial = Box::pin(start_council(&store, req.clone()));
        assert!(futures_util::poll!(&mut initial).is_pending());
        assert_eq!(recorded.call_count(), 1);
        assert_eq!(blocked.calls.load(Ordering::SeqCst), 1);
        drop(initial);
        req.council_id = Some(store.list_councils().unwrap()[0].id.clone());
        req.participants[0].provider = p1.clone();
        req.participants[1].provider = p2.clone();
        let result = start_council(&store, req).await.unwrap();
        assert!(result
            .proposals
            .iter()
            .any(|p| p.payload.summary == "From checkpoint"));

        assert_eq!(p1.call_count(), 3); // 1 initial + 2 schema-correction retries
        assert_eq!(p2.call_count(), 0); // Replayed from checkpoint!
        assert_eq!(result.status, CouncilStatus::Decided); // Detail with no escalations auto-decides
    }

    #[test]
    fn escalation_rules_cover_all_triggers() {
        let base = ProposalPayload {
            summary: "s".into(),
            approach: "a".into(),
            touched_paths: vec!["src/a.rs".into()],
            ..Default::default()
        };
        let p_a = CouncilProposalDto {
            label: "方案甲".into(),
            payload: base.clone(),
            vendor: None,
            model: None,
        };
        assert!(evaluate_escalations(CouncilLevel::Detail, std::slice::from_ref(&p_a)).is_empty());
        assert!(
            !evaluate_escalations(CouncilLevel::Direction, std::slice::from_ref(&p_a)).is_empty()
        );

        let mut wide = base.clone();
        wide.touched_paths = vec!["1".into(), "2".into(), "3".into(), "4".into()];
        let p_wide = CouncilProposalDto {
            label: "方案乙".into(),
            payload: wide,
            vendor: None,
            model: None,
        };
        let delta_reasons = evaluate_escalations(CouncilLevel::Detail, &[p_a.clone(), p_wide]);
        assert!(delta_reasons.iter().any(|r| r.contains("3x")));

        let mut sec = base.clone();
        sec.security_sensitive = true;
        sec.public_interface_changes = true;
        sec.beyond_request = true;
        sec.open_questions = vec!["which auth?".into()];
        sec.touched_paths = vec![".github/workflows/ci.yml".into()];
        let p_sec = CouncilProposalDto {
            label: "方案丙".into(),
            payload: sec,
            vendor: None,
            model: None,
        };
        let reasons = evaluate_escalations(CouncilLevel::Detail, &[p_sec]);
        assert_eq!(reasons.len(), 5);
    }

    #[tokio::test]
    async fn three_schema_failures_fail_cleanly() {
        let (_dir, store) = setup_store();
        let bad = ScriptedProvider::new(vec!["bad1", "bad2", "bad3"]);
        let result = start_council(
            &store,
            StartCouncilRequest {
                review_mode: None,
                council_id: None,
                hub_session_id: None,
                ticket_id: None,
                repo_cwd: "/tmp/repo".into(),
                level: Some(CouncilLevel::Detail),
                preference: PlanningPreference::Balanced,
                prompt: "Do Z".into(),
                participants: vec![CouncilParticipant {
                    reasoning_effort: None,
                    vendor: Vendor::Codex,
                    model: "gpt-5".into(),
                    profile: None,
                    provider: bad.clone(),
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(bad.call_count(), 3);
        assert_eq!(result.status, CouncilStatus::Failed);
        assert!(!result.escalation_reasons.is_empty());
    }
    #[tokio::test]
    async fn milestone_cross_critique_is_anonymous_and_once_per_seat() {
        let (_dir, store) = setup_store();
        let first = valid_payload_json("Codex model-alpha proposes a change", &["src/a.rs"]);
        let first_r2 = valid_payload_json("revised alpha", &["src/a.rs"]);
        let second = valid_payload_json("Claude model-beta proposes another", &["src/b.rs"]);
        let p1 = ScriptedProvider::new(vec![&first, &first_r2]);
        let p2 = ScriptedProvider::new(vec![&second, &second]);
        let result = start_council(
            &store,
            StartCouncilRequest {
                review_mode: Some(ReviewMode::MilestoneCrossReview),
                council_id: None,
                hub_session_id: None,
                ticket_id: None,
                repo_cwd: "/tmp/repo".into(),
                level: None,
                preference: PlanningPreference::Balanced,
                prompt: "Design".into(),
                participants: vec![
                    CouncilParticipant {
                        vendor: Vendor::Codex,
                        model: "model-alpha".into(),
                        reasoning_effort: None,
                        profile: None,
                        provider: p1.clone(),
                    },
                    CouncilParticipant {
                        vendor: Vendor::Claude,
                        model: "model-beta".into(),
                        reasoning_effort: None,
                        profile: None,
                        provider: p2.clone(),
                    },
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.status, CouncilStatus::AwaitingUser);
        for p in [p1, p2] {
            assert_eq!(p.call_count(), 2);
            let prompts = p.seen_prompts.lock().unwrap();
            assert!(prompts[1].contains("Original task:\nDesign"));
            let prompt = prompts[1].to_lowercase();
            for name in ["codex", "claude", "model-alpha", "model-beta"] {
                assert!(!prompt.contains(name), "{prompt}");
            }
        }
        assert_eq!(result.proposals[0].payload.summary, "revised alpha");
        assert!(result
            .proposals
            .iter()
            .all(|p| p.vendor.is_none() && p.model.is_none()));
    }

    #[tokio::test]
    async fn mcode_can_hold_council_seat_and_remains_blind_until_resolved() {
        let (_dir, store) = setup_store();
        let p_codex = ScriptedProvider::new(vec![&valid_payload_json("Plan Codex", &["src/a.rs"])]);
        let p_mcode = ScriptedProvider::new(vec![&valid_payload_json("Plan Mcode", &["src/b.rs"])]);

        let council = start_council(
            &store,
            StartCouncilRequest {
                review_mode: None,
                council_id: None,
                hub_session_id: Some("hub".into()),
                ticket_id: None,
                repo_cwd: "/tmp/repo".into(),
                level: None,
                preference: PlanningPreference::Balanced,
                prompt: "Design feature M".into(),
                participants: vec![
                    CouncilParticipant {
                        reasoning_effort: None,
                        vendor: Vendor::Codex,
                        model: "gpt-5.3-codex".into(),
                        profile: None,
                        provider: p_codex.clone(),
                    },
                    CouncilParticipant {
                        reasoning_effort: None,
                        vendor: Vendor::Mcode,
                        model: "MiniMax-M4".into(),
                        profile: None,
                        provider: p_mcode.clone(),
                    },
                ],
            },
        )
        .await
        .unwrap();

        assert_eq!(council.status, CouncilStatus::AwaitingUser);
        assert_eq!(council.proposals.len(), 2);
        for prop in &council.proposals {
            assert_eq!(prop.vendor, None);
            assert_eq!(prop.model, None);
        }

        let mcode_label = council
            .proposals
            .iter()
            .find(|p| p.payload.summary == "Plan Mcode")
            .unwrap()
            .label
            .clone();
        let decided =
            resolve_council(&store, &council.id, &mcode_label, Some("pick mcode".into())).unwrap();
        let revealed = decided
            .proposals
            .iter()
            .find(|p| p.label == mcode_label)
            .unwrap();
        assert_eq!(revealed.vendor, Some(Vendor::Mcode));
        assert_eq!(revealed.model.as_deref(), Some("MiniMax-M4"));
    }

    #[test]
    fn parse_proposal_payload_accepts_narration_before_final_json() {
        let payload_json = valid_payload_json("Plan after narration", &["src/lib.rs"]);
        let raw = format!(
            "Let me inspect `fn f() {{ 1 }}` and {{\"tool\":\"read\"}}.\n\n```json\n{payload_json}\n```"
        );
        let parsed = parse_proposal_payload(&raw).unwrap();
        assert_eq!(parsed.summary, "Plan after narration");
        assert!(parse_proposal_payload("123").is_err());
        assert!(parse_proposal_payload("plain prose without json").is_err());
    }

    #[tokio::test]
    async fn council_plan_freezes_profile_in_digest_and_rejects_profile_swap() {
        let (_dir, store) = setup_store();
        let provider_b = ScriptedProvider::new(vec![&valid_payload_json("From B", &["a"])]);
        let provider_a = ScriptedProvider::new(vec![&valid_payload_json("From A", &["a"])]);
        let mut req = scoped_request(provider_b.clone());
        req.participants[0].profile = Some(SeatProfile::Profile {
            id: "profile-b".into(),
        });
        interrupt(&store, &mut req, 1).await;
        let id = req.council_id.clone().unwrap();

        let raw: String = store
            .read({
                let id = id.clone();
                move |db| {
                    Ok(db.query_row(
                        "SELECT execution_json FROM councils WHERE id=?1",
                        [id],
                        |r| r.get(0),
                    )?)
                }
            })
            .unwrap();
        let mut stored_plan: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            stored_plan["frozen_seats"][0]["profile"],
            serde_json::json!({"kind": "profile", "id": "profile-b"})
        );
        assert_eq!(stored_plan["frozen_seats"][0]["model"], "test-model");
        assert_eq!(stored_plan["frozen_seats"][0]["reasoning_effort"], "high");

        // Changing the frozen profile id in SQLite must break the digest.
        let mut tampered = stored_plan.clone();
        tampered["frozen_seats"][0]["profile"]["id"] = serde_json::json!("profile-a");
        store
            .write({
                let id = id.clone();
                let tampered_raw = serde_json::to_string(&tampered).unwrap();
                move |db| {
                    db.execute(
                        "UPDATE councils SET execution_json=?2 WHERE id=?1",
                        [id, tampered_raw],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        assert!(matches!(
            start_council(&store, req.clone()).await,
            Err(Error::Refused(_))
        ));
        assert_eq!(provider_b.call_count(), 0);

        // Restore original plan; swapping profile-a in the request must be refused.
        stored_plan["frozen_seats"][0]["profile"]["id"] = serde_json::json!("profile-b");
        store
            .write({
                let id = id.clone();
                let orig_raw = serde_json::to_string(&stored_plan).unwrap();
                move |db| {
                    db.execute(
                        "UPDATE councils SET execution_json=?2 WHERE id=?1",
                        [id, orig_raw],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let mut swapped = req.clone();
        swapped.participants[0].profile = Some(SeatProfile::Profile {
            id: "profile-a".into(),
        });
        swapped.participants[0].provider = provider_a.clone();
        assert!(matches!(
            start_council(&store, swapped).await,
            Err(Error::Refused(_))
        ));
        assert_eq!(provider_a.call_count(), 0);

        // Resuming with the frozen profile succeeds.
        let finished = start_council(&store, req).await.unwrap();
        assert_eq!(finished.status, CouncilStatus::AwaitingUser);
        assert_eq!(provider_b.call_count(), 1);
        assert_eq!(provider_a.call_count(), 0);
    }

    #[tokio::test]
    async fn council_prepare_pauses_council_on_resume_resolution_failure_and_keeps_legacy_digest() {
        let (_dir, store) = setup_store();
        let provider = ScriptedProvider::new(vec![&valid_payload_json("Plan", &["a"])]);
        let mut req = scoped_request(provider.clone());
        req.participants[0].profile = Some(SeatProfile::OneShotCli {
            cli: "codex".into(),
        });
        interrupt(&store, &mut req, 1).await;
        let id = req.council_id.clone().unwrap();

        let mut seen_plan = None;
        let err = CouncilOptions {
            council_id: Some(id.clone()),
            ticket_id: None,
            level: None,
            preference: None,
            prompt: "Original task".into(),
            seats: None,
            review_mode: None,
        }
        .prepare(&store, "/tmp/repo".into(), Some("hub".into()), |_, _| {
            seen_plan = current_resume_seat_plan();
            Err(Error::Refused(
                "Council paused: one-shot CLI 'codex' no longer available".into(),
            ))
        })
        .err()
        .unwrap();
        assert!(matches!(err, Error::Refused(ref msg) if msg.contains("codex")));
        assert!(matches!(seen_plan, Some(ResumeSeatPlan::Frozen(ref fs)) if fs.len() == 1));
        let paused = store.council(&id).unwrap();
        assert_eq!(paused.status, CouncilStatus::AwaitingUser);
        assert_eq!(
            paused.escalation_reasons,
            vec!["Council paused: one-shot CLI 'codex' no longer available"]
        );
        assert_eq!(provider.call_count(), 0);

        // Verify a legacy plan without frozen_seats still loads and exposes Legacy.
        let legacy_seats = vec![polyclave_proto::RolePresetDto {
            role: polyclave_proto::AgentRole::CouncilSeat,
            vendor: Vendor::Codex,
            model: Some("test-model".into()),
            reasoning_effort: Some(ReasoningEffort::High),
            updated_at: String::new(),
        }];
        let legacy_plan = Plan::legacy_for_test(
            legacy_seats,
            PlanningPreference::Balanced,
            "/tmp/repo",
            None,
            "Legacy topic",
            CouncilLevel::Detail,
        )
        .unwrap();
        let legacy_council = store
            .create_council_for_hub(
                NewCouncil {
                    ticket_id: None,
                    repo_cwd: "/tmp/repo".into(),
                    level: CouncilLevel::Detail,
                    preference: PlanningPreference::Balanced,
                    prompt: "Legacy topic".into(),
                },
                Some("hub".into()),
                Some(serde_json::to_string(&legacy_plan).unwrap()),
            )
            .unwrap();
        let mut legacy_seen = None;
        let legacy_err = CouncilOptions {
            council_id: Some(legacy_council.id.clone()),
            ticket_id: None,
            level: None,
            preference: None,
            prompt: "Legacy topic".into(),
            seats: None,
            review_mode: None,
        }
        .prepare(&store, "/tmp/repo".into(), Some("hub".into()), |_, _| {
            legacy_seen = current_resume_seat_plan();
            Err(Error::Refused(
                "Council paused: legacy council seat for vendor Codex matches 2 available profiles"
                    .into(),
            ))
        })
        .err()
        .unwrap();
        assert!(matches!(legacy_err, Error::Refused(_)));
        assert_eq!(legacy_seen, Some(ResumeSeatPlan::Legacy));
        let legacy_after = store.council(&legacy_council.id).unwrap();
        assert_eq!(legacy_after.status, CouncilStatus::AwaitingUser);
        assert!(legacy_after.escalation_reasons[0].contains("2 available profiles"));
    }
}
