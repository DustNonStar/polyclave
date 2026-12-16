//! Hub providers and the canonical conversation boundary.
pub mod api_provider;
pub mod branch_cleanup;
pub mod cli_provider;
pub mod council;
pub mod curation;
pub mod evolution;
pub mod local_git;
pub mod notify;
pub mod pr_gate;
pub mod provider;
pub mod publish_origin;
pub mod repo_tools;
pub mod routing;
pub mod scm;
pub mod scm_observer;
pub mod settlement;
pub mod triage;
pub mod usage;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("provider profile is invalid or unavailable")]
    Profile,
    #[error("provider credential is unavailable")]
    Credential,
    #[error("the provider thread is unavailable")]
    MissingThread,
    #[error("the user stopped the Hub turn")]
    Cancelled,
    #[error("the user stopped the Hub turn before release")]
    CancelledBeforeStart,
    #[error("the provider did not start")]
    NotStarted,
    #[error("provider could not complete the request")]
    Transport,
    #[error("{}", format_turn_stalled(*limit))]
    TurnStalled {
        quiet: std::time::Duration,
        limit: std::time::Duration,
    },
    #[error("provider returned HTTP {status}{}", if detail.is_empty() { String::new() } else { format!(": {detail}") })]
    Http { status: u16, detail: String },
    #[error("provider returned an invalid or incomplete stream")]
    Protocol,
    #[error("provider response exceeded the configured bound")]
    Limit,
    #[error("the local conversation ledger could not be accessed")]
    Store,
    #[error("requested action is outside the registered scope")]
    Policy,
    #[error("{0}")]
    Refused(String),
    #[error("Required Ticket mandate could not be read; restore it and retry the review")]
    ReviewMandateUnreadable,
    #[error("Required Ticket mandate is not configured; supply it and retry the review")]
    ReviewMandateMissing,
    #[error("The candidate changed; reload the PR gate and review the latest candidate before approving")]
    StaleCandidate,
    #[error("review verdict could not be verified")]
    InvalidReview(Box<pr_gate::RejectedReview>),
    #[error("review coverage could not be verified")]
    ReviewCoverage,
    #[error("{0}")]
    ReviewerVendor(String),
    #[error("the destination branch is not this gate's to publish")]
    Publish,
}

fn format_turn_stalled(limit: std::time::Duration) -> String {
    let amount = if limit.subsec_millis() == 0 && limit.as_secs() > 0 {
        if limit.as_secs().is_multiple_of(60) {
            format!("{} min", limit.as_secs() / 60)
        } else {
            format!("{} s", limit.as_secs())
        }
    } else {
        format!("{} ms", limit.as_millis())
    };
    // The host prefixes the error and ends the sentence, so this text carries no
    // trailing full stop of its own.
    format!(
        "Stopped after {amount} with no activity (no output, no tool call, no running command). Send a message to continue"
    )
}

pub type Result<T> = std::result::Result<T, Error>;
