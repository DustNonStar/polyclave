//! Single exhaustive truth source for "needs human attention" states.
//!
//! Every `match` below intentionally omits `_` wildcard arms so adding a new
//! status variant fails compilation until its attention semantics are decided.
use crate::{CouncilStatus, PrGateStatus, RunStatus, TicketStatus};

pub fn run_needs_attention(status: RunStatus) -> Option<&'static str> {
    match status {
        RunStatus::NeedsReview => Some("Run needs review"),
        RunStatus::Failed => Some("Run failed"),
        RunStatus::Pending | RunStatus::Running | RunStatus::Done | RunStatus::Interrupted => None,
    }
}

pub fn pr_gate_needs_attention(status: PrGateStatus) -> Option<&'static str> {
    match status {
        PrGateStatus::AwaitingHumanApproval => Some("PR gate awaiting your approval"),
        PrGateStatus::AwaitingMerger => Some("PR gate waiting for the merger on GitHub"),
        PrGateStatus::ScopeViolation => Some("PR gate has scope violations"),
        PrGateStatus::Escalated => Some("PR gate escalated for human review"),
        PrGateStatus::Failed => Some("PR gate failed"),
        PrGateStatus::Pending
        | PrGateStatus::Reviewing
        | PrGateStatus::ReviseRequested
        | PrGateStatus::AwaitingChecks
        | PrGateStatus::Approved
        | PrGateStatus::AutoMergeArmed
        | PrGateStatus::Merged
        | PrGateStatus::Paused => None,
    }
}

pub fn council_needs_attention(status: CouncilStatus) -> Option<&'static str> {
    match status {
        CouncilStatus::AwaitingUser => Some("Council awaiting decision"),
        CouncilStatus::Running
        | CouncilStatus::Decided
        | CouncilStatus::Cancelled
        | CouncilStatus::Failed => None,
    }
}

pub fn ticket_needs_attention(status: TicketStatus) -> Option<&'static str> {
    match status {
        TicketStatus::Proposed => Some("Ticket awaiting your confirmation"),
        TicketStatus::BlockedOnUser => Some("Ticket is waiting for you"),
        TicketStatus::Active | TicketStatus::Done | TicketStatus::Cancelled => None,
    }
}

/// `status` is the state of a maintenance job, as its change event carries it.
pub fn maintenance_needs_attention(status: &str) -> Option<&'static str> {
    match status {
        "ineffective" => Some("Build cache cleanup is freeing no space"),
        "failing" => Some("Build cache cleanup keeps failing"),
        _ => None,
    }
}

#[cfg(test)]
mod awaiting_checks_tests {
    use super::*;

    #[test]
    fn awaiting_checks_is_not_human_attention() {
        let status: PrGateStatus = serde_json::from_str("\"awaiting_checks\"").unwrap();
        assert_eq!(pr_gate_needs_attention(status), None);
        assert_eq!(
            serde_json::to_string(&status).unwrap(),
            "\"awaiting_checks\""
        );
    }
}
