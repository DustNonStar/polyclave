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
pub mod stage_delivery;
pub mod stage_report;
pub mod stage_review;
pub mod triage;
pub mod usage;
/// Shared with the runner, which records it; see `polyclave_store`.
pub use polyclave_store::run_telemetry;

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
    /// Carries no detail: the withheld text must not reach an error or a log.
    #[error("review withheld: publication safety could not be confirmed")]
    PublicationRefused,
    #[error("{0}")]
    ReviewerVendor(String),
    #[error("the destination branch is not this gate's to publish")]
    Publish,
    /// A one-shot reviewer call failed for a reason the host observed itself.
    /// `stage` is `Unknown` when the failure does not tell where it happened.
    #[error("review call failed: {} at {}", .class.as_str(), .stage.as_str())]
    ReviewFailed {
        class: ReviewErrorClass,
        stage: ReviewStage,
        exit_code: Option<i32>,
    },
    /// A review chunk failed for good, with one redacted record per attempt.
    #[error("review failed: {} at {}", .0.last.error_class.as_str(), .0.last.stage.as_str())]
    ReviewFailure(Box<pr_gate::ReviewFailure>),
}

/// Declares a fieldless enum with one fixed name per variant, used both in
/// stored JSON and in messages.
macro_rules! named_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $name { $($variant,)+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
                out.serialize_str(self.as_str())
            }
        }
    };
}

named_enum! {
    /// Why a review call failed. Only typed errors, HTTP statuses, exit codes
    /// and the host's own bounds select a class; model or vendor text never does.
    ReviewErrorClass {
        Timeout => "timeout",
        Transport => "transport",
        Authentication => "authentication",
        Quota => "quota",
        RateLimit => "rate_limit",
        Permission => "permission",
        Protocol => "protocol",
        Parse => "parse",
        Cancelled => "cancelled",
        ProcessExit => "process_exit",
        Unknown => "unknown",
    }
}

named_enum! {
    /// The last stage of a review call that the host observed.
    ReviewStage {
        CliLaunch => "cli_launch",
        AcpHandshake => "acp_handshake",
        SessionCreate => "session_create",
        PromptSend => "prompt_send",
        ModelWait => "model_wait",
        ToolWait => "tool_wait",
        FinalOutput => "final_output",
        Parse => "parse",
        Validation => "validation",
        Unknown => "unknown",
    }
}

impl Error {
    /// The class of this error when a reviewer call returned it.
    pub fn review_class(&self) -> ReviewErrorClass {
        use ReviewErrorClass as Class;
        match self {
            Self::ReviewFailed { class, .. } => *class,
            Self::ReviewFailure(failure) => failure.last.error_class,
            Self::TurnStalled { .. } => Class::Timeout,
            Self::Http { status, .. } => match status {
                401 => Class::Authentication,
                402 => Class::Quota,
                403 => Class::Permission,
                408 | 504 => Class::Timeout,
                429 => Class::RateLimit,
                500..=599 => Class::Transport,
                _ => Class::Protocol,
            },
            Self::Transport => Class::Transport,
            Self::Credential => Class::Authentication,
            Self::Cancelled | Self::CancelledBeforeStart => Class::Cancelled,
            Self::Protocol | Self::Limit => Class::Protocol,
            Self::InvalidReview(_) | Self::ReviewCoverage | Self::PublicationRefused => {
                Class::Parse
            }
            Self::Profile
            | Self::MissingThread
            | Self::NotStarted
            | Self::Store
            | Self::Policy
            | Self::Refused(_)
            | Self::ReviewMandateUnreadable
            | Self::ReviewMandateMissing
            | Self::StaleCandidate
            | Self::ReviewerVendor(_)
            | Self::Publish => Class::Unknown,
        }
    }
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

/// Fixed upper bound for waiting on an unconfirmable Hub turn or one-shot stop
/// or pipe drain before recording stop-unknown, handing the process identity
/// to isolation recovery, and returning.
pub const UNCONFIRMABLE_STOP_WAIT_BOUND: std::time::Duration = std::time::Duration::from_secs(3);

/// Delay before escalating a Unix Hub stop with `kill_process_tree`, capped to
/// stay within `UNCONFIRMABLE_STOP_WAIT_BOUND`.
pub const SUPERVISOR_STOP_ESCALATION_DELAY: std::time::Duration = std::time::Duration::from_secs(2);

/// Scheduling grace added on top of `UNCONFIRMABLE_STOP_WAIT_BOUND` when
/// `CancelOnDrop` waits for a cancelled one-shot worker thread to hand off.
pub const CANCEL_DROP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopUnknownSource {
    HubTurn,
    OneShot,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StopUnknownRecord {
    pub source: StopUnknownSource,
    pub turn_id: Option<i64>,
    pub identity: Option<polyclave_os::ProcessIdentity>,
    pub reason: String,
}

static ISOLATION_RECOVERY: std::sync::OnceLock<std::sync::Mutex<Vec<StopUnknownRecord>>> =
    std::sync::OnceLock::new();

fn isolation_recovery_queue() -> &'static std::sync::Mutex<Vec<StopUnknownRecord>> {
    ISOLATION_RECOVERY.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Hand an unconfirmed Hub turn or one-shot process identity to isolation
/// recovery so callers never claim the process stopped and recovery can track
/// and sweep the identity.
pub fn hand_off_stop_unknown(record: StopUnknownRecord) {
    if let Some(identity) = &record.identity {
        eprintln!(
            "polyclave-hub: {:?} stop unconfirmed (pid={}, started_at={}); handed to isolation recovery: {}",
            record.source, identity.pid, identity.started_at, record.reason
        );
    } else {
        eprintln!(
            "polyclave-hub: {:?} stop unconfirmed (no process identity); handed to isolation recovery: {}",
            record.source, record.reason
        );
    }
    if let Ok(mut queue) = isolation_recovery_queue().lock() {
        queue.push(record);
    }
}

/// Snapshot all stop-unknown records currently handed to isolation recovery.
pub fn pending_stop_unknown_records() -> Vec<StopUnknownRecord> {
    isolation_recovery_queue()
        .lock()
        .map(|q| q.clone())
        .unwrap_or_default()
}

/// Attempt to exclude any process identities handed to isolation recovery.
/// Releases the queue mutex before calling `exclude_old_supervisor` so other
/// threads are never blocked during OS probes. Records whose process cannot
/// yet be confirmed gone remain queued; records without a process identity
/// cannot be confirmed in-memory (they are tracked in SQLite until reboot)
/// and are dropped from the in-memory queue so they do not leak forever.
pub fn sweep_stop_unknown_recovery() -> usize {
    let pending = match isolation_recovery_queue().lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(_) => return 0,
    };
    let mut excluded = 0usize;
    let mut remaining = Vec::new();
    for record in pending {
        let Some(identity) = &record.identity else {
            continue;
        };
        match polyclave_os::exclude_old_supervisor(identity) {
            Ok(()) => {
                excluded += 1;
            }
            Err(_) => {
                remaining.push(record);
            }
        }
    }
    if !remaining.is_empty() {
        if let Ok(mut queue) = isolation_recovery_queue().lock() {
            queue.extend(remaining);
        }
    }
    excluded
}
