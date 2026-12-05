//! Hub providers and the canonical conversation boundary.
pub mod api_provider;
pub mod cli_provider;
pub mod council;
pub mod curation;
pub mod evolution;
pub mod notify;
pub mod pr_gate;
pub mod provider;
pub mod publish_origin;
pub mod repo_tools;
pub mod routing;
pub mod scm;
pub mod scm_observer;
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
    #[error("{}", format_turn_timeout(*idle, *budget))]
    TurnTimeout {
        idle: bool,
        budget: std::time::Duration,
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
    #[error("review coverage could not be verified")]
    ReviewCoverage,
    #[error("{0}")]
    ReviewerVendor(String),
    #[error("the destination branch is not this gate's to publish")]
    Publish,
}

fn format_turn_timeout(idle: bool, budget: std::time::Duration) -> String {
    let amount = if budget.subsec_millis() == 0 && budget.as_secs() > 0 {
        format!("{} s", budget.as_secs())
    } else {
        format!("{} ms", budget.as_millis())
    };
    if idle {
        format!("Hub turn idle for {amount}")
    } else {
        format!("Hub turn exceeded {amount}")
    }
}

pub type Result<T> = std::result::Result<T, Error>;
