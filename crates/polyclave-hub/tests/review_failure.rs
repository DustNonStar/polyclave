//! The class of a failed review call comes from typed signals only, and what is
//! said about it is fixed text.

use polyclave_hub::{
    pr_gate::{check_review_verdict, sanitized_gate_failure, ReviewFailure, ReviewOutcome},
    Error, ReviewErrorClass as Class, ReviewStage as Stage,
};
use polyclave_proto::ReviewVerdict;
use std::time::Duration;

/// Assembled at run time, so that nobody who reviews this file has to quote it.
/// It also names other classes, which must not be read from a detail.
fn detail() -> String {
    let prefix: String = ['g', 'h', 'p', '_'].iter().collect();
    let home = ["/", "Us", "ers", "/", "someone"].concat();
    format!("{prefix}fixture {home} timed out: quota, rate limit, HTTP 401")
}

fn http(status: u16) -> Error {
    Error::Http {
        status,
        detail: detail(),
    }
}

fn failed(class: Class) -> Error {
    Error::ReviewFailed {
        class,
        stage: Stage::ModelWait,
        exit_code: None,
    }
}

#[test]
fn typed_signals_select_the_class_and_ambiguous_ones_stay_unknown() {
    let contradictory = ReviewOutcome {
        verdict: ReviewVerdict::Approve,
        comments: format!("{}\nVERDICT: REQUEST CHANGES", detail()),
    };
    let stalled = Error::TurnStalled {
        quiet: Duration::from_secs(2),
        limit: Duration::from_secs(1),
    };
    let cases = [
        (stalled, Class::Timeout),
        (http(408), Class::Timeout),
        (http(504), Class::Timeout),
        (Error::Transport, Class::Transport),
        (http(500), Class::Transport),
        (http(503), Class::Transport),
        (Error::Credential, Class::Authentication),
        (http(401), Class::Authentication),
        (http(402), Class::Quota),
        (http(429), Class::RateLimit),
        (http(403), Class::Permission),
        (Error::Protocol, Class::Protocol),
        (Error::Limit, Class::Protocol),
        (http(400), Class::Protocol),
        (http(404), Class::Protocol),
        (
            check_review_verdict(&contradictory, None).unwrap_err(),
            Class::Parse,
        ),
        (Error::ReviewCoverage, Class::Parse),
        (Error::PublicationRefused, Class::Parse),
        (Error::Cancelled, Class::Cancelled),
        (Error::CancelledBeforeStart, Class::Cancelled),
        (failed(Class::ProcessExit), Class::ProcessExit),
        (Error::Refused(detail()), Class::Unknown),
        (Error::NotStarted, Class::Unknown),
        (Error::Store, Class::Unknown),
        (Error::Policy, Class::Unknown),
    ];
    for (error, class) in &cases {
        assert_eq!(error.review_class(), *class, "{class:?}");
        let text = sanitized_gate_failure(error);
        assert!(!text.contains("fixture") && !text.contains("someone"));
    }
    for class in Class::ALL {
        assert!(cases.iter().any(|(_, seen)| seen == class), "{class:?}");
        assert_eq!(failed(*class).review_class(), *class);
    }
}

#[test]
fn stored_names_and_summaries_are_fixed_and_distinct() {
    let classes: Vec<_> = Class::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        classes,
        [
            "timeout",
            "transport",
            "authentication",
            "quota",
            "rate_limit",
            "permission",
            "protocol",
            "parse",
            "cancelled",
            "process_exit",
            "unknown",
        ]
    );
    let stages: Vec<_> = Stage::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(
        stages,
        [
            "cli_launch",
            "acp_handshake",
            "session_create",
            "prompt_send",
            "model_wait",
            "tool_wait",
            "final_output",
            "parse",
            "validation",
            "unknown",
        ]
    );
    assert_eq!(serde_json::json!(Class::RateLimit), "rate_limit");
    assert_eq!(serde_json::json!(Stage::ToolWait), "tool_wait");
    let summaries: std::collections::BTreeSet<_> = Class::ALL
        .iter()
        .map(|class| ReviewFailure::summary(*class))
        .collect();
    assert_eq!(summaries.len(), Class::ALL.len());
    assert_eq!(
        sanitized_gate_failure(&failed(Class::Timeout)),
        "review call failed: timeout at model_wait"
    );
}
