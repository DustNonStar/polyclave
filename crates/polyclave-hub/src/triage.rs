use crate::{Error, Result};
use polyclave_core::runs::{RunManager, RunRequest};
use polyclave_proto::RunDto;
use polyclave_store::{Store, TicketIntent, MAX_TICKET_RUNS};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Component, Path};

pub mod workflows;

#[derive(Clone)]
pub struct Triage {
    store: Store,
    runs: RunManager,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mandate {
    pub goal: String,
    pub allowed_paths: Vec<String>,
    pub forbidden_actions: Vec<String>,
    pub acceptance_criteria: Vec<String>,
}
impl Mandate {
    fn valid(&self) -> bool {
        !self.goal.trim().is_empty()
            && !self.allowed_paths.is_empty()
            && self.allowed_paths.iter().all(|p| {
                !p.is_empty()
                    && !p.contains(['\\', ':'])
                    && Path::new(p)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
            })
    }
}
/// A retry of the same Lead action should not mint another basis or budget.
/// Callers can supply a distinct request ID for a later, independent action.
pub fn lead_action_key(scope: &serde_json::Value, text: &str, origin: Option<i64>) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(json!([scope, text, origin]).to_string().as_bytes());
    format!("lead-action-{digest:x}")
}

/// The admission rule for an actor the host observed, given the policy row for
/// that repository: `(mode, bot_actors, human_actors)`.
///
/// Identity comes from a trusted observer, never from message text. A bot, a
/// configured bot actor, or an `off` policy is ignored; an `auto` policy that
/// names this verified human is eligible; anything else is a proposal.
pub fn inference_verdict(
    policy: &(String, Vec<String>, Vec<String>),
    actor: &str,
    verified_human: bool,
    is_bot: bool,
) -> InferredAdmission {
    let (mode, bots, humans) = policy;
    if mode == "off" || is_bot || bots.iter().any(|a| a.eq_ignore_ascii_case(actor)) {
        return InferredAdmission::Ignored;
    }
    if mode == "auto" && verified_human && humans.iter().any(|a| a.eq_ignore_ascii_case(actor)) {
        return InferredAdmission::Eligible;
    }
    InferredAdmission::Proposal
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InferredAdmission {
    Ignored,
    Proposal,
    Eligible,
}
impl Triage {
    pub fn new(store: Store, runs: RunManager) -> Self {
        Self { store, runs }
    }
    pub fn explicit(
        &self,
        hub: &str,
        message: i64,
        title: &str,
        mandate: Mandate,
        max: u32,
    ) -> Result<TicketIntent> {
        self.explicit_with_basis(
            hub,
            polyclave_store::TicketBasis::Message(message),
            title,
            mandate,
            max,
        )
    }
    pub fn explicit_with_basis(
        &self,
        hub: &str,
        message: polyclave_store::TicketBasis,
        title: &str,
        mandate: Mandate,
        max: u32,
    ) -> Result<TicketIntent> {
        if !(1..=MAX_TICKET_RUNS).contains(&max) {
            return Err(Error::Refused(format!(
                "max_runs must be between 1 and {MAX_TICKET_RUNS}"
            )));
        }
        if !mandate.valid() {
            return Err(Error::Refused("provide a valid ticket mandate".into()));
        }
        let result = self
            .store
            .hub_ticket_with_basis(hub, message, title, json!(mandate), max);
        result.map_err(|err| match err {
            polyclave_store::Error::TicketMessageNotFound => {
                Error::Refused("message not found in this session".into())
            }
            polyclave_store::Error::TicketMessageUsed => {
                Error::Refused("this message already has a ticket".into())
            }
            polyclave_store::Error::Invalid(_) => {
                Error::Refused("provide a valid ticket title and mandate".into())
            }
            _ => Error::Store,
        })
    }
    pub fn worker_receipt(&self, run: &str) -> Result<Option<String>> {
        self.store.hub_worker_receipt(run).map_err(|_| Error::Store)
    }
    /// Identity comes from a trusted observer, never from message text.
    pub fn inferred(
        &self,
        repo: &str,
        actor: &str,
        verified_human: bool,
        is_bot: bool,
    ) -> Result<InferredAdmission> {
        let policy = self
            .store
            .hub_inference_policy(repo)
            .map_err(|_| Error::Store)?;
        Ok(inference_verdict(&policy, actor, verified_human, is_bot))
    }
    /// Checks `ticket` for a mesh `worker_run` the way [`Triage::dispatch`]
    /// checks it for a local Run: owned by `hub`, a valid mandate, the same
    /// repository and, for a first dispatch (`first`), active with budget left;
    /// an exhausted Ticket moves to `blocked_on_user`. Returns the repository
    /// recorded on the Ticket and `instructions` wrapped in its mandate. The
    /// charge itself is made atomically by `Store::charge_remote_dispatch`.
    pub fn remote_ticket(
        &self,
        hub: &str,
        ticket: &str,
        repo: &str,
        instructions: &str,
        first: bool,
    ) -> Result<(String, String)> {
        let (saved, mandate) = self
            .store
            .hub_ticket_mandate(ticket)
            .map_err(|_| Error::Policy)?;
        if saved.hub != hub {
            return Err(Error::Policy);
        }
        let mandate: Mandate = serde_json::from_value(mandate).map_err(|_| Error::Policy)?;
        if !mandate.valid() {
            return Err(Error::Policy);
        }
        let same_repo = saved.repo == repo
            || matches!(
                (
                    polyclave_os::canonical_real_path(Path::new(&saved.repo)),
                    polyclave_os::canonical_real_path(Path::new(repo)),
                ),
                (Ok(a), Ok(b)) if a == b
            );
        if !same_repo {
            return Err(Error::Policy);
        }
        if first {
            self.store
                .hub_ticket_for_dispatch(hub, ticket, &saved.repo)
                .map_err(|_| Error::Policy)?;
        }
        Ok((saved.repo, under_mandate(&mandate, instructions)))
    }
    pub fn dispatch(&self, mut request: RunRequest) -> Result<(RunDto, bool)> {
        if !request.review_only
            && polyclave_core::runs::instructions_begin_with_review_only(&request.instructions)
        {
            return Err(Error::Refused(
                polyclave_core::runs::REVIEW_ONLY_FLAG_REQUIRED.into(),
            ));
        }
        let ticket = request.ticket_id.as_ref().ok_or(Error::Policy)?.clone();
        request.repo_cwd =
            polyclave_os::canonical_real_path(&request.repo_cwd).map_err(|_| Error::Policy)?;
        let repo = request.repo_cwd.to_str().ok_or(Error::Policy)?;
        let (role, project, _) = self
            .store
            .hub_scope(&request.hub_session_id)
            .map_err(|_| Error::Policy)?;
        if role != "hub" || project != repo {
            return Err(Error::Policy);
        }
        let (saved, mandate) = self
            .store
            .hub_ticket_mandate(&ticket)
            .map_err(|_| Error::Policy)?;
        if saved.hub != request.hub_session_id || saved.repo != repo {
            return Err(Error::Policy);
        }
        let mandate: Mandate = serde_json::from_value(mandate).map_err(|_| Error::Policy)?;
        if !mandate.valid() {
            return Err(Error::Policy);
        }
        // Compare the same mandate-wrapped instructions that were admitted.
        // Only a new request may check/close the budget and reserve a slot.
        request.instructions = under_mandate(&mandate, &request.instructions);
        match self.runs.accept_hub_task(request) {
            Ok(r) => Ok(r),
            Err(polyclave_store::Error::BudgetExceededError) => {
                let _ = self.store.hub_close_ticket_budget(&ticket);
                Err(Error::Policy)
            }
            Err(polyclave_store::Error::Refused(msg)) => Err(Error::Refused(msg)),
            Err(_) => Err(Error::Policy),
        }
    }
}

/// The Worker's instructions, prefixed with the Ticket mandate as host data.
fn under_mandate(mandate: &Mandate, instructions: &str) -> String {
    format!(
        "Owner Ticket mandate (host data):\n{}\n\nTask under this mandate:\n{}",
        json!(mandate),
        instructions
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use polyclave_core::mirror::MirrorManager;
    use polyclave_proto::Vendor;
    use std::{process::Command, sync::Arc};
    fn fixture() -> (tempfile::TempDir, Store, Triage, RunRequest) {
        let t = tempfile::tempdir().unwrap();
        for dir in ["repo", "state", "other"] {
            std::fs::create_dir(t.path().join(dir)).unwrap();
        }
        let repo = polyclave_os::canonical_real_path(&t.path().join("repo")).unwrap();
        for args in [
            vec!["init", "-b", "main", "--template="],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        ] {
            let out = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?}", out.stderr);
        }
        let store = Store::open(t.path().join("ledger")).unwrap();
        let path = repo.to_str().unwrap().to_owned();
        store.write(move|db|{
            db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                VALUES('p','test','codex_cli','[]','now');")?;
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                VALUES('hub','test','hub',?1,'p','test','now')",[path])?;
            Ok(())
        }).unwrap();
        let git = Arc::new(MirrorManager::new(&t.path().join("state")).unwrap());
        let runs = RunManager::new(store.clone(), git);
        let triage = Triage::new(store.clone(), runs);
        let req = RunRequest {
            hub_session_id: "hub".into(),
            request_id: "dispatch-1".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: repo,
            instructions: "change one file".into(),
            base_branch: "main".into(),
            ticket_id: None,
            review_only: false,
        };
        (t, store, triage, req)
    }
    fn mandate() -> Mandate {
        Mandate {
            goal: "edit specified file".into(),
            allowed_paths: vec!["src/lib.rs".into()],
            forbidden_actions: vec!["no merge".into()],
            acceptance_criteria: vec!["tests pass".into()],
        }
    }
    #[test]
    fn explicit_ticket_counts_budget_once_and_worker_receipts_cannot_self_trigger_twice() {
        let (_t, s, triage, mut a) = fixture();
        let id = s
            .hub_enqueue("hub", "ticket1", "approve one run")
            .unwrap()
            .id;
        let ticket = triage.explicit("hub", id, "title", mandate(), 1).unwrap();
        assert_eq!(
            triage
                .explicit("hub", id, "title", mandate(), 1)
                .unwrap()
                .id,
            ticket.id
        );
        assert!(triage.explicit("hub", id, "title", mandate(), 2).is_err());
        a.ticket_id = Some(ticket.id.clone());
        let (r, fresh) = triage.dispatch(a.clone()).unwrap();
        assert!(fresh);
        a.request_id = "different-request".into();
        assert!(triage.dispatch(a).is_err());
        let saved = s.hub_ticket_mandate(&ticket.id).unwrap().0;
        assert_eq!((saved.used, saved.status.as_str()), (1, "blocked_on_user"));
        assert!(triage.worker_receipt(&r.id).unwrap().is_none());
        let id = r.id.clone();
        s.write(move |db| {
            db.execute("UPDATE runs SET status='failed' WHERE id=?1", [id])?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            triage.worker_receipt(&r.id).unwrap().as_deref(),
            Some("hub")
        );
        assert!(triage.worker_receipt(&r.id).unwrap().is_none());
    }

    #[test]
    fn explicit_ticket_refusals_identify_invalid_budget_and_message() {
        let (_t, store, triage, _req) = fixture();
        let message = store
            .hub_enqueue("hub", "reasons", "make ticket")
            .unwrap()
            .id;
        assert_eq!(
            triage
                .explicit("hub", message, "title", mandate(), 21)
                .unwrap_err()
                .to_string(),
            "max_runs must be between 1 and 20"
        );
        assert_eq!(
            triage
                .explicit("hub", -1, "title", mandate(), 1)
                .unwrap_err()
                .to_string(),
            "message not found in this session"
        );
        triage
            .explicit("hub", message, "title", mandate(), 1)
            .unwrap();
        assert_eq!(
            triage
                .explicit("hub", message, "different", mandate(), 1)
                .unwrap_err()
                .to_string(),
            "this message already has a ticket"
        );
    }

    #[test]
    fn cross_repo_is_blocked_and_untrusted_actor_cannot_auto_admit() {
        let (t, s, triage, mut req) = fixture();
        let id = s.hub_enqueue("hub", "ticket", "approve").unwrap().id;
        let ticket = triage.explicit("hub", id, "title", mandate(), 4).unwrap();
        req.ticket_id = Some(ticket.id.clone());
        req.repo_cwd = t.path().join("other");
        assert!(triage.dispatch(req).is_err());
        let saved = s.hub_ticket_mandate(&ticket.id).unwrap().0;
        assert_eq!((saved.used, saved.status.as_str()), (0, "active"));
        let repo = saved.repo.clone();
        s.write(move|db|{db.execute("INSERT INTO admission_policies(repo_cwd,inferred_mode,bot_actors_json,human_actors_json,updated_at)
             VALUES(?1,'auto','[\"bot\"]','[\"human\"]','now')",[repo])?;Ok(())}).unwrap();
        for who in ["bot", "BOT"] {
            assert_eq!(
                triage.inferred(&saved.repo, who, true, false).unwrap(),
                InferredAdmission::Ignored
            );
        }
        assert_eq!(
            triage.inferred(&saved.repo, "human", false, false).unwrap(),
            InferredAdmission::Proposal
        );
        assert_eq!(
            triage.inferred(&saved.repo, "human", true, true).unwrap(),
            InferredAdmission::Ignored
        );
        assert_eq!(
            triage.inferred(&saved.repo, "human", true, false).unwrap(),
            InferredAdmission::Eligible
        );
    }

    #[test]
    fn dispatch_refuses_review_only_instructions_without_flag_and_honors_flag() {
        let (_t, s, triage, mut req) = fixture();
        let id = s.hub_enqueue("hub", "ticket-rev", "review").unwrap().id;
        let ticket = triage.explicit("hub", id, "review", mandate(), 4).unwrap();
        req.ticket_id = Some(ticket.id);

        req.instructions = "Review only, inspect main without edits".into();
        req.review_only = false;
        let err = triage.dispatch(req.clone()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "instructions say review only; pass review_only=true"
        );
        let saved = s
            .hub_ticket_mandate(req.ticket_id.as_deref().unwrap())
            .unwrap()
            .0;
        assert_eq!(saved.used, 0);

        // Explicit review_only=true succeeds regardless of instruction wording.
        req.request_id = "dispatch-rev-explicit".into();
        req.instructions = "Inspect main and summarize findings".into();
        req.review_only = true;
        let (run, created) = triage.dispatch(req).unwrap();
        assert!(created);
        let work = triage
            .runs
            .begin(&run.id, polyclave_proto::TurnMode::Start)
            .unwrap();
        assert!(work.review_only);
    }

    #[test]
    fn last_slot_replay_is_read_only_and_checks_the_current_scope_and_payload() {
        let (dir, store, triage, mut request) = fixture();
        let authorize = |key: &str| {
            let msg = store.hub_enqueue("hub", key, "work").unwrap();
            triage
                .explicit("hub", msg.id, key, mandate(), 1)
                .unwrap()
                .id
        };
        let ticket = authorize("one");
        let other = authorize("two");
        request.ticket_id = Some(ticket.clone());
        triage.runs.set_local_run_cap(1).unwrap();
        let (run, fresh) = triage.dispatch(request.clone()).unwrap();
        assert!(fresh);

        // Both budgets (Ticket and host concurrency) are now full.
        request.repo_cwd.push(".");
        let (same, created) = triage.dispatch(request.clone()).unwrap();
        assert!(!created);
        assert_eq!(same, run);
        for change in [
            json!({"instructions":"different"}),
            json!({"ticket_id":other}),
            json!({"base_branch":"other"}),
            json!({"vendor":"claude"}),
            json!({"model":"different"}),
            json!({"reasoning_effort":"high"}),
            json!({"review_only":true}),
            json!({"hub_session_id":"another"}),
            json!({"repo_cwd":dir.path().join("other")}),
        ] {
            let mut args = json!({
                "hub_session_id":"hub", "request_id":request.request_id,
                "vendor":"codex", "instructions":request.instructions,
                "ticket_id":ticket, "repo_cwd":request.repo_cwd, "base_branch":"main"
            });
            args.as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            assert!(triage
                .dispatch(serde_json::from_value(args).unwrap())
                .is_err());
        }
        assert_eq!(triage.runs.list().unwrap().len(), 1);
        assert_eq!(triage.runs.active_local_runs().unwrap(), 1);
        let saved = store.hub_ticket_mandate(&ticket).unwrap().0;
        assert_eq!((saved.used, saved.status.as_str()), (1, "active"));
        assert_eq!(store.hub_ticket_mandate(&other).unwrap().0.used, 0);

        // A genuinely new request still goes through the outer budget gate.
        let mut new = request.clone();
        new.request_id = "another".into();
        assert!(triage.dispatch(new).is_err());
        let saved = store.hub_ticket_mandate(&ticket).unwrap().0;
        assert_eq!((saved.used, saved.status.as_str()), (1, "blocked_on_user"));
        store
            .write(|db| {
                db.execute(
                    "UPDATE runs SET status='interrupted' WHERE request_id='dispatch-1'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let (current, created) = triage.dispatch(request.clone()).unwrap();
        assert!(!created);
        assert_eq!(current.id, run.id);
        assert_eq!(current.status, polyclave_proto::RunStatus::Interrupted);
        assert_eq!(triage.runs.active_local_runs().unwrap(), 0);
        assert_eq!(
            store.hub_ticket_mandate(&ticket).unwrap().0.status,
            "blocked_on_user"
        );
        store
            .write(|db| {
                db.execute("UPDATE sessions SET repo_cwd='moved' WHERE id='hub'", [])?;
                Ok(())
            })
            .unwrap();
        assert!(triage.dispatch(request).is_err());
    }

    #[test]
    fn concurrent_last_slot_dispatches_share_one_admission() {
        let (_dir, store, triage, mut request) = fixture();
        let msg = store.hub_enqueue("hub", "once", "work").unwrap();
        let ticket = triage.explicit("hub", msg.id, "one", mandate(), 1).unwrap();
        request.ticket_id = Some(ticket.id.clone());
        let barrier = std::sync::Barrier::new(2);
        let run = || {
            barrier.wait();
            triage.dispatch(request.clone()).unwrap()
        };
        let ((a, first), (b, second)) = std::thread::scope(|scope| {
            let other = scope.spawn(run);
            (run(), other.join().unwrap())
        });
        assert_eq!(a.id, b.id);
        assert_ne!(first, second);
        assert_eq!(triage.runs.active_local_runs().unwrap(), 1);
        let saved = store.hub_ticket_mandate(&ticket.id).unwrap().0;
        assert_eq!((saved.used, saved.status.as_str()), (1, "active"));
    }

    #[test]
    fn dispatch_exhaustion_records_budget_blocked_reason_and_refund_reopens() {
        let (tmp, store, triage, mut request) = fixture();
        let runner = polyclave_core::runner::TurnRunner::new(
            triage.runs.clone(),
            &tmp.path().join("state"),
            "fixture-boot".into(),
            polyclave_core::runner::RunnerConfig {
                supervisor: "fixture-only".into(),
                mcp_url: "http://127.0.0.1:4310/mcp".into(),
                codex: "fixture-only".into(),
                claude: "fixture-only".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap();
        let msg = store.hub_enqueue("hub", "budget-triage", "work").unwrap();
        let ticket = triage.explicit("hub", msg.id, "one", mandate(), 1).unwrap();
        request.ticket_id = Some(ticket.id.clone());
        let (run1, created) = triage.dispatch(request.clone()).unwrap();
        assert!(created);

        let mut req2 = request.clone();
        req2.request_id = "dispatch-2".into();
        assert!(triage.dispatch(req2).is_err());
        let blocked = store.hub_ticket_mandate(&ticket.id).unwrap().0;
        assert_eq!(blocked.status, "blocked_on_user");
        assert_eq!(blocked.blocked_reason.as_deref(), Some("budget"));

        assert_eq!(runner.recover().unwrap(), 0);
        assert_eq!(
            triage.runs.get(&run1.id).unwrap().status,
            polyclave_proto::RunStatus::Interrupted
        );
        let reopened = store.hub_ticket_mandate(&ticket.id).unwrap().0;
        assert_eq!(reopened.status, "active");
        assert_eq!(reopened.blocked_reason, None);
        assert_eq!(reopened.used, 0);

        let mut req3 = request;
        req3.request_id = "dispatch-3".into();
        let (_, created) = triage.dispatch(req3).unwrap();
        assert!(created);
    }
}
