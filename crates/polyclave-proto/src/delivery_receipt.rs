//! Structured failure receipts for delivery steps (D08).
//!
//! Rust-only for now: these types are not part of the generated UI protocol.
use serde::{Deserialize, Serialize};

/// Why a delivery step stopped.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    ScopeViolation,
    ProtectedAction,
    HostCheckFailed,
    OldTestRegression,
    ReviewBlocked,
    CiFailed,
    TargetMoved,
    MergeConflict,
    Interrupted,
    PolicyRefused,
}

/// The protection tier of the action that failed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedActionTier {
    Ordinary,
    Expandable,
    Protected,
}

/// One failed delivery step, with enough facts to decide the next action.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StructuredFailureReceipt {
    pub category: FailureCategory,
    pub tier: ProtectedActionTier,
    pub summary: String,
    pub affected_paths: Vec<String>,
    pub expected_sha: Option<String>,
    /// `None` when nothing was observed, for example when the branch is gone.
    pub observed_sha: Option<String>,
    pub recoverable: bool,
    pub next_action: String,
    pub evidence_refs: Vec<String>,
    /// UTC, `YYYY-MM-DDTHH:MM:SS.mmmZ`.
    pub recorded_at: String,
}
