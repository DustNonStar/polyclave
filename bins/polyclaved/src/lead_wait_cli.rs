//! `polyclaved wait`: the external lead's wait, as a command that ends.
//!
//! It only asks a running daemon. It never starts one.
use crate::lead_http;
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

const USAGE: &str =
    "usage: polyclaved wait [--repo <path>] [--ack <cursor>] [--timeout-secs <n>] (default 3 hours)";
const DEFAULT_TIMEOUT_SECS: u32 = 3 * 60 * 60;
/// The longest wait the daemon takes in one request.
const ROUND_SECS: u64 = 300;
/// Time for an answer on top of what the daemon was asked to wait.
const ANSWER_GRACE: Duration = Duration::from_secs(10);
const UNREACHABLE_AFTER: Duration = Duration::from_secs(120);
const RETRY_PAUSE: Duration = Duration::from_millis(500);

/// The daemon and the clock, replaced in tests.
trait Link {
    fn now(&self) -> Instant;
    fn pause(&mut self, time: Duration);
    /// Status and body. An error means that no answer came.
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        deadline: Instant,
    ) -> Result<(u16, String), String>;
}

#[derive(Debug, PartialEq)]
struct Options {
    repo: Option<PathBuf>,
    ack: Option<i64>,
    timeout_secs: u32,
}

/// Why the command ends without items.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Failed(String),
    Rejected(String),
    Unreachable,
    LostControl(String),
    TimeOver,
}

impl End {
    fn code(&self) -> i32 {
        match self {
            Self::Failed(_) => 1,
            Self::Rejected(_) => 2,
            Self::Unreachable => 4,
            Self::LostControl(_) => 5,
            Self::TimeOver => 124,
        }
    }

    fn message(&self) -> &str {
        match self {
            Self::Failed(message) | Self::Rejected(message) | Self::LostControl(message) => message,
            Self::Unreachable => "the daemon did not answer for two minutes",
            Self::TimeOver => "time over",
        }
    }
}

struct Waiter<'a, L> {
    link: &'a mut L,
    deadline: Instant,
    down_since: Option<Instant>,
}

impl<L: Link> Waiter<'_, L> {
    /// One answered request, repeated while the daemon gives no answer. `path`
    /// gets the seconds to wait; only a waiting request uses them.
    fn ask(
        &mut self,
        method: &str,
        path: impl Fn(u64) -> String,
        body: Option<&Value>,
        waits: bool,
    ) -> Result<(String, Value), End> {
        loop {
            let now = self.link.now();
            let left = self.deadline.saturating_duration_since(now);
            if left.is_zero() {
                return Err(End::TimeOver);
            }
            // After a failure, only probe: a long round would hide for how long
            // there has been no answer.
            let round = if self.down_since.is_some() {
                1
            } else {
                (left.as_secs() + u64::from(left.subsec_nanos() > 0)).min(ROUND_SECS)
            };
            let answer_by = if waits {
                Duration::from_secs(round) + ANSWER_GRACE
            } else if self.down_since.is_some() {
                ANSWER_GRACE
            } else {
                lead_http::DEFAULT_HTTP_TIMEOUT
            };
            let reply = self.link.call(method, &path(round), body, now + answer_by);
            let reason = match reply {
                // A restarting daemon answers 503, or 401 while its token changes.
                Ok((status @ (401 | 503), _)) => format!("HTTP {status}"),
                Ok((status, text)) => {
                    self.down_since = None;
                    return accept(status, text);
                }
                Err(reason) => reason,
            };
            let now = self.link.now();
            let since = match self.down_since {
                Some(since) => since,
                None => {
                    eprintln!("polyclaved wait: no answer ({reason}), trying again");
                    *self.down_since.insert(now)
                }
            };
            if now.duration_since(since) >= UNREACHABLE_AFTER {
                return Err(End::Unreachable);
            }
            self.link
                .pause(RETRY_PAUSE.min(self.deadline.saturating_duration_since(now)));
        }
    }
}

fn accept(status: u16, text: String) -> Result<(String, Value), End> {
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let said = value["error"]
        .as_str()
        .or_else(|| value["message"].as_str())
        .unwrap_or("no reason given");
    match status {
        200 if value.is_object() => Ok((text, value)),
        409 if value["code"] == "control_conflict" => {
            Err(End::LostControl(format!("control was lost: {said}")))
        }
        400 => Err(End::Rejected(format!("the daemon refused: {said}"))),
        _ => Err(End::Failed(format!(
            "unexpected answer, HTTP {status}: {said}"
        ))),
    }
}

/// The daemon's answer with items, as it sent it.
fn wait_for_items<L: Link>(
    link: &mut L,
    repo: &str,
    ack: Option<i64>,
    timeout: Duration,
) -> Result<String, End> {
    let deadline = link.now() + timeout;
    let mut waiter = Waiter {
        link,
        deadline,
        down_since: None,
    };
    let encoded = crate::lead_mcp_tools::percent_encode_query_component(repo);
    let (_, state) = waiter.ask(
        "GET",
        |_| format!("/api/projects/control-mode?repo_cwd={encoded}"),
        None,
        false,
    )?;
    if state["control_mode"] != "external_hub" {
        return Err(End::LostControl(format!(
            "the project is not in external_hub mode: {repo}"
        )));
    }
    let epoch = state["control_epoch"]
        .as_i64()
        .ok_or_else(|| End::Failed("the daemon sent no control epoch".into()))?;
    if let Some(cursor) = ack {
        // Repeating it is harmless, so a lost answer is no problem.
        let body = json!({"repo_cwd": repo, "epoch": epoch, "cursor": cursor});
        waiter.ask("POST", |_| "/api/controller/ack".into(), Some(&body), false)?;
    }
    eprintln!("polyclaved wait: waiting");
    loop {
        let (text, answer) = waiter.ask(
            "GET",
            |secs| format!("/api/controller/wait?repo_cwd={encoded}&epoch={epoch}&timeout={secs}"),
            None,
            true,
        )?;
        match answer["timed_out"].as_bool() {
            Some(false) => return Ok(text),
            Some(true) => {}
            None => return Err(End::Failed("unexpected answer from the daemon".into())),
        }
    }
}

struct Local {
    state: PathBuf,
    /// Set by the environment. Without it the running daemon is looked up.
    fixed_port: Option<u16>,
    port: Option<u16>,
}

impl Link for Local {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        deadline: Instant,
    ) -> Result<(u16, String), String> {
        let port = match self.fixed_port.or(self.port) {
            Some(port) => port,
            None => crate::daemon::running_port(&self.state)?,
        };
        let token = std::env::var("POLYCLAVE_TOKEN").ok();
        let credential = lead_http::resolve_credential(&self.state, token.as_deref())
            .map_err(lead_http::DaemonError::into_message)?;
        let reply =
            lead_http::http_json_call(port, method, path, &credential, body, deadline, None);
        // A daemon that restarted may listen on another port.
        self.port =
            matches!(reply, Ok((status, _)) if !matches!(status, 401 | 503)).then_some(port);
        match reply {
            Ok((status, text)) => Ok((status, lead_http::scrub_text(&text, &credential))),
            Err(err) => Err(lead_http::scrub_text(&err.into_message(), &credential)),
        }
    }
}

/// The same settings as `scripts/lead/wait.sh`: a daemon URL, then a non-zero
/// port, else whatever daemon runs on the state directory.
fn configured_port(url: Option<&str>, port: Option<&str>) -> Result<Option<u16>, String> {
    match (url, port) {
        (Some(url), _) if !url.is_empty() => crate::lead_mcp::parse_loopback_port(url).map(Some),
        (_, None | Some("" | "0")) => Ok(None),
        (_, Some(port)) => port
            .parse()
            .map(Some)
            .map_err(|_| "POLYCLAVE_PORT must be a valid u16".into()),
    }
}

fn parse(args: &[OsString]) -> Option<Options> {
    let mut options = Options {
        repo: None,
        ack: None,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    };
    let mut args = args.iter();
    while let Some(name) = args.next() {
        let value = args.next()?;
        match name.to_str()? {
            "--repo" => options.repo = Some(PathBuf::from(value)),
            "--ack" => options.ack = Some(value.to_str()?.parse().ok().filter(|c| *c >= 0)?),
            "--timeout-secs" => {
                options.timeout_secs = value.to_str()?.parse().ok().filter(|s| *s > 0)?
            }
            _ => return None,
        }
    }
    Some(options)
}

fn run(args: &[OsString]) -> Result<String, End> {
    let options = parse(args).ok_or_else(|| End::Rejected(USAGE.into()))?;
    let repo = options.repo.unwrap_or_else(|| PathBuf::from("."));
    let repo = polyclave_os::canonical_real_path(&repo)
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
        .ok_or_else(|| End::Rejected(format!("no such repository folder\n{USAGE}")))?;
    let var = |name| std::env::var(name).ok();
    let fixed_port = configured_port(
        var("POLYCLAVE_DAEMON_URL").as_deref(),
        var("POLYCLAVE_PORT").as_deref(),
    )
    .map_err(End::Rejected)?;
    let state = crate::state_dir().map_err(|err| End::Failed(format!("state directory: {err}")))?;
    let mut link = Local {
        state,
        fixed_port,
        port: None,
    };
    let timeout = Duration::from_secs(options.timeout_secs.into());
    wait_for_items(&mut link, &repo, options.ack, timeout)
}

pub(crate) fn command(args: &[OsString]) -> i32 {
    match run(args) {
        Ok(answer) => {
            // Not `println!`: a closed stdout must end the command, not panic.
            let mut out = std::io::stdout().lock();
            match writeln!(out, "{answer}").and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        Err(end) => {
            eprintln!("polyclaved wait: {}", end.message());
            end.code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    enum Step {
        Reply(u16, &'static str),
        /// No answer, after this long.
        Silent(Duration),
    }

    /// Answers from a script, on a clock that only calls and pauses move.
    struct Fake {
        start: Instant,
        now: Instant,
        steps: VecDeque<Step>,
        calls: Vec<String>,
        /// What happens once the script is used up.
        silent: bool,
    }

    const EXTERNAL: &str = r#"{"control_mode":"external_hub","control_epoch":7}"#;
    const TIMED_OUT: &str = r#"{"timed_out":true,"items":[]}"#;
    const ITEMS: &str = r#"{"timed_out":false,"cursor":9,"items":[]}"#;

    impl Fake {
        fn new(steps: impl IntoIterator<Item = Step>) -> Self {
            let start = Instant::now();
            Self {
                start,
                now: start,
                steps: steps.into_iter().collect(),
                calls: Vec::new(),
                silent: false,
            }
        }

        fn wait(&mut self, ack: Option<i64>, secs: u64) -> Result<String, End> {
            wait_for_items(self, "/r", ack, Duration::from_secs(secs))
        }

        fn timeouts(&self) -> Vec<&str> {
            self.calls
                .iter()
                .filter_map(|call| call.split_once("&timeout=").map(|(_, secs)| secs))
                .collect()
        }
    }

    impl Link for Fake {
        fn now(&self) -> Instant {
            self.now
        }

        fn pause(&mut self, time: Duration) {
            self.now += time;
        }

        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _deadline: Instant,
        ) -> Result<(u16, String), String> {
            let body = body.map(Value::to_string).unwrap_or_default();
            self.calls.push(format!("{method} {path}{body}"));
            match self.steps.pop_front() {
                Some(Step::Reply(status, text)) => {
                    // A round that times out took as long as it was asked to.
                    if text == TIMED_OUT {
                        let secs = path.rsplit_once('=').unwrap().1.parse().unwrap();
                        self.now += Duration::from_secs(secs);
                    }
                    Ok((status, text.into()))
                }
                Some(Step::Silent(time)) => {
                    self.now += time;
                    Err("refused".into())
                }
                None => {
                    assert!(self.silent, "unexpected call: {:?}", self.calls);
                    Err("refused".into())
                }
            }
        }
    }

    use Step::{Reply, Silent};

    #[test]
    fn asks_in_rounds_until_the_time_is_over() {
        let mut fake = Fake::new([
            Reply(200, EXTERNAL),
            Reply(200, TIMED_OUT),
            Reply(200, TIMED_OUT),
            Reply(200, TIMED_OUT),
        ]);
        assert_eq!(fake.wait(None, 700), Err(End::TimeOver));
        assert_eq!(fake.timeouts(), ["300", "300", "100"]);
        assert_eq!(End::TimeOver.code(), 124);
    }

    #[test]
    fn prints_the_answer_as_sent_after_the_ack() {
        let mut fake = Fake::new([
            Reply(200, EXTERNAL),
            Reply(200, r#"{"position":4}"#),
            Reply(200, ITEMS),
        ]);
        assert_eq!(fake.wait(Some(4), 60).as_deref(), Ok(ITEMS));
        assert!(fake.calls[1].starts_with("POST /api/controller/ack"));
        assert!(fake.calls[1].contains(r#""cursor":4"#));
        assert!(fake.calls[2].contains("&epoch=7&"));
    }

    #[test]
    fn a_failed_ack_ends_before_any_wait() {
        for (status, body, code) in [
            (400, r#"{"error":"past the head"}"#, 2),
            (403, r#"{"error":"Owner token required"}"#, 1),
            (409, r#"{"code":"control_conflict"}"#, 5),
        ] {
            let mut fake = Fake::new([Reply(200, EXTERNAL), Reply(status, body)]);
            assert_eq!(fake.wait(Some(4), 60).unwrap_err().code(), code);
            assert_eq!(fake.calls.len(), 2);
        }
    }

    #[test]
    fn a_lost_ack_is_repeated_and_the_epoch_is_kept_over_a_restart() {
        let mut fake = Fake::new([
            Reply(200, EXTERNAL),
            Silent(Duration::ZERO),
            Reply(200, r#"{"position":4}"#),
            Reply(503, r#"{"code":"daemon_shutdown"}"#),
            Silent(Duration::from_secs(60)),
            Reply(401, "{}"),
            Reply(200, ITEMS),
        ]);
        assert_eq!(fake.wait(Some(4), 600).as_deref(), Ok(ITEMS));
        assert_eq!(fake.calls[1], fake.calls[2]);
        assert_eq!(fake.timeouts(), ["300", "1", "1", "1"]);
        let modes = fake.calls.iter().filter(|c| c.contains("control-mode"));
        assert_eq!(modes.count(), 1);
    }

    #[test]
    fn gives_up_after_two_minutes_without_an_answer() {
        let mut fake = Fake::new([Reply(200, EXTERNAL)]);
        fake.silent = true;
        assert_eq!(fake.wait(None, 3600), Err(End::Unreachable));
        assert_eq!(fake.now - fake.start, UNREACHABLE_AFTER);

        // A shorter wait ends as time over.
        let mut fake = Fake::new([]);
        fake.silent = true;
        assert_eq!(fake.wait(None, 30), Err(End::TimeOver));
        assert_eq!(fake.now - fake.start, Duration::from_secs(30));
    }

    #[test]
    fn ends_when_the_lead_does_not_have_control() {
        let internal = r#"{"control_mode":"internal_hub","control_epoch":8}"#;
        let mut fake = Fake::new([Reply(200, internal)]);
        let end = fake.wait(Some(4), 60).unwrap_err();
        assert!(end.message().contains("not in external_hub mode"));
        assert_eq!((end.code(), fake.calls.len()), (5, 1));

        let lost = r#"{"code":"control_conflict","error":"epoch"}"#;
        let mut fake = Fake::new([Reply(200, EXTERNAL), Reply(409, lost)]);
        assert_eq!(fake.wait(None, 60).unwrap_err().code(), 5);
    }

    #[test]
    fn arguments_and_port_settings() {
        let parsed = |args: &[&str]| parse(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(parsed(&[]).unwrap().timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert_eq!(
            parsed(&["--repo", "x", "--ack", "3", "--timeout-secs", "5"]),
            Some(Options {
                repo: Some("x".into()),
                ack: Some(3),
                timeout_secs: 5
            })
        );
        for bad in [
            &["--ack"][..],
            &["--ack", "-1"],
            &["--timeout-secs", "0"],
            &["--other", "1"],
        ] {
            assert_eq!(parsed(bad), None, "{bad:?}");
        }
        assert_eq!(configured_port(None, None), Ok(None));
        assert_eq!(configured_port(Some(""), Some("0")), Ok(None));
        assert_eq!(configured_port(None, Some("4311")), Ok(Some(4311)));
        assert_eq!(
            configured_port(Some("http://127.0.0.1:4312"), Some("4311")),
            Ok(Some(4312))
        );
        assert!(configured_port(Some("http://example.invalid:1"), None).is_err());
        assert!(configured_port(None, Some("x")).is_err());
    }
}
