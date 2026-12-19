use crate::{
    provider::{
        FunctionCall, HubModelProvider, HubReply, HubRequest, ProviderEvent, ProviderFuture,
        ToolCall,
    },
    Error, Result,
};
use futures_util::StreamExt;
use polyclave_adapters::output::{contains_secret, Redactor, MAX_SECRET_BYTES};
use polyclave_store::Store;
use reqwest::{header, redirect::Policy, Client, Url};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::sync::broadcast;
use zeroize::Zeroizing;

trait Credentials: Send + Sync + 'static {
    fn read(&self, binding: &CredentialBinding) -> Result<Zeroizing<String>>;
}

struct NativeCredentials;
impl Credentials for NativeCredentials {
    fn read(&self, binding: &CredentialBinding) -> Result<Zeroizing<String>> {
        polyclave_os::read_provider_credential_cached(&binding.service, &binding.account)
            .map(Zeroizing::new)
            .map_err(|_| Error::Credential)
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct CredentialBinding {
    pub service: String,
    pub account: String,
}
impl CredentialBinding {
    /// Changing the registered endpoint requires a distinct credential entry.
    fn bound(id: &str, account: &str, base: &Url) -> Self {
        let scope = format!("{id}\0{base}");
        Self {
            service: format!("Polyclave.Provider.{:x}", Sha256::digest(scope.as_bytes())),
            account: account.into(),
        }
    }
}

pub struct ApiHubProvider {
    client: Client,
    endpoint: Url,
    binding: CredentialBinding,
    models: HashSet<String>,
    credentials: Arc<dyn Credentials>,
    before_send: Option<Arc<dyn Fn() -> Result<()> + Send + Sync>>,
}
impl ApiHubProvider {
    pub fn from_registered(store: &Store, id: &str) -> Result<Self> {
        let row=store.read(|db| {
            Ok(db.query_row("SELECT base_url,keyring_account,models_json FROM provider_profiles WHERE id=?1 AND kind='openai_compat'",[id], |r| {
                Ok((r.get::<_,Option<String>>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?))
            })?)
        }).map_err(|_| Error::Profile)?;
        let models: Vec<String> = serde_json::from_str(&row.2).map_err(|_| Error::Profile)?;
        Self::new(
            id,
            row.0.as_deref().ok_or(Error::Profile)?,
            row.1.as_deref().ok_or(Error::Profile)?,
            models,
            Arc::new(NativeCredentials),
            false,
        )
    }
    pub fn is_official_deepseek(&self) -> bool {
        self.endpoint.scheme() == "https"
            && self.endpoint.host_str() == Some("api.deepseek.com")
            && self.endpoint.port().is_none()
    }
    pub fn credential_binding(&self) -> &CredentialBinding {
        &self.binding
    }
    /// Run a durable recorder right before the HTTP request leaves the host
    /// (after model validation and credential lookup succeed).
    pub fn with_before_send(mut self, hook: Arc<dyn Fn() -> Result<()> + Send + Sync>) -> Self {
        self.before_send = Some(hook);
        self
    }

    fn new(
        id: &str,
        base: &str,
        account: &str,
        models: Vec<String>,
        credentials: Arc<dyn Credentials>,
        _fixture: bool,
    ) -> Result<Self> {
        let mut base = Url::parse(base).map_err(|_| Error::Profile)?;
        let allowed_scheme = base.scheme() == "https"
            || (base.scheme() == "http" && base.host_str() == Some("127.0.0.1"));
        if !allowed_scheme
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || id.is_empty()
            || account.trim().is_empty()
            || models.is_empty()
            || models.iter().any(|m| m.trim().is_empty())
        {
            return Err(Error::Profile);
        }
        let path = base.path().trim_end_matches('/').to_owned();
        let mut segments = base.path_segments_mut().map_err(|_| Error::Profile)?;
        if path != "/" {
            segments.pop_if_empty();
        }
        drop(segments);
        let binding = CredentialBinding::bound(id, account, &base);
        let mut endpoint = base;
        endpoint
            .path_segments_mut()
            .map_err(|_| Error::Profile)?
            .pop_if_empty()
            .push("chat")
            .push("completions");
        let client = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            client,
            endpoint,
            binding,
            models: models.into_iter().collect(),
            credentials,
            before_send: None,
        })
    }

    async fn run(
        &self,
        req: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> Result<HubReply> {
        let model = if req.model.trim().is_empty() || req.model.trim() == "default" {
            // Legacy sessions and model-less council seats need the same fallback
            // regardless of profile load order or the HashSet's random seed.
            self.models.iter().min().cloned().ok_or(Error::Profile)?
        } else {
            req.model
        };
        if !self.models.contains(&model) || req.messages.is_empty() {
            return Err(Error::Profile);
        }
        let credentials = self.credentials.clone();
        let binding = self.binding.clone();
        let secret = tokio::task::spawn_blocking(move || credentials.read(&binding))
            .await
            .map_err(|_| Error::Credential)??;
        if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
            return Err(Error::Credential);
        }
        let mut body = json!({
            "model": model,
            "messages": req.messages,
            "stream": true,
            "stream_options": { "include_usage": true }
        });
        if !req.tools.is_empty() {
            body["tools"] = json!(req.tools);
        }
        if let Some(before_send) = self.before_send.clone() {
            tokio::task::spawn_blocking(move || before_send())
                .await
                .map_err(|_| Error::Store)??;
        }
        let response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&**secret)
            .header(header::ACCEPT, "text/event-stream")
            .json(&body)
            .send()
            .await
            .map_err(|_| Error::Transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(provider_error(status.as_u16()));
        }
        let event_stream = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"))
            });
        if !event_stream {
            return Err(Error::Protocol);
        }
        let mut bytes = response.bytes_stream();
        let mut parser = Decoder::default();
        let mut result = Accumulated {
            secret: &secret,
            ..Default::default()
        };
        while let Some(chunk) = bytes.next().await {
            let chunk = chunk.map_err(|_| Error::Transport)?;
            for frame in parser.accept(&chunk)? {
                if frame == "[DONE]" {
                    let reply = result.finish(&events)?;
                    let _ = events.send(ProviderEvent::Finished);
                    return Ok(reply);
                }
                result.event(&frame, &events)?;
            }
        }
        Err(Error::Protocol)
    }
}
impl HubModelProvider for ApiHubProvider {
    fn complete(
        &self,
        req: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> ProviderFuture<'_> {
        Box::pin(self.run(req, events))
    }
}

const FRAME_LIMIT: usize = 256 * 1024;
const RESULT_LIMIT: usize = 2 * 1024 * 1024;

// The public Error is also the daemon's durable history and change event.
// Keep the status, never arbitrary upstream body text, even on HTTP 200/SSE.
fn provider_error(status: u16) -> Error {
    let detail = match status {
        400 | 422 => "provider rejected the request",
        401 | 403 => "provider authorization failed",
        402 => "provider quota or billing limit",
        404 => "provider endpoint or model not found",
        408 | 504 => "provider timeout",
        429 => "rate limit hit",
        500..=599 => "provider service error",
        _ => "provider request failed",
    };
    Error::Http {
        status,
        detail: detail.into(),
    }
}

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: String,
}
impl Decoder {
    fn accept(&mut self, bytes: &[u8]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for &b in bytes {
            if b != b'\n' {
                if self.line.len() >= FRAME_LIMIT {
                    return Err(Error::Limit);
                }
                self.line.push(b);
                continue;
            }
            let line = std::str::from_utf8(&self.line)
                .map_err(|_| Error::Protocol)?
                .trim_end_matches('\r');
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(std::mem::take(&mut self.data));
                }
            } else if let Some(field) = line.strip_prefix("data:") {
                let field = field.strip_prefix(' ').unwrap_or(field);
                if self.data.len() + field.len() + 1 > FRAME_LIMIT {
                    return Err(Error::Limit);
                }
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(field);
            }
            self.line.clear();
        }
        Ok(out)
    }
}

#[derive(Default)]
struct CallParts {
    id: String,
    name: String,
    arguments: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Finish {
    Stop,
    ToolCalls,
}

#[derive(Default)]
struct Accumulated<'a> {
    secret: &'a str,
    text: Redactor,
    reasoning: Redactor,
    reply: HubReply,
    calls: BTreeMap<u32, CallParts>,
    size: usize,
    finish_reason: Option<Finish>,
}
impl Accumulated<'_> {
    fn event(&mut self, frame: &str, events: &broadcast::Sender<ProviderEvent>) -> Result<()> {
        self.size = self
            .size
            .checked_add(frame.len())
            .filter(|n| *n <= RESULT_LIMIT)
            .ok_or(Error::Limit)?;
        let v: Value = serde_json::from_str(frame).map_err(|_| Error::Protocol)?;
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            let status = err["code"]
                .as_u64()
                .and_then(|c| u16::try_from(c).ok())
                .filter(|code| (400..600).contains(code))
                .unwrap_or(502);
            return Err(provider_error(status));
        }
        if let Some(usage) = v.get("usage").filter(|u| u.is_object()) {
            self.reply.usage = Some(json!({
                "total_tokens":usage["total_tokens"].as_u64(),
                "prompt_tokens":usage["prompt_tokens"].as_u64(),
                "completion_tokens":usage["completion_tokens"].as_u64(),
                "cost":usage["cost"].as_f64().filter(|v|*v>=0.)
            }));
        }
        let Some(choices_val) = v.get("choices").filter(|c| !c.is_null()) else {
            return Ok(());
        };
        let choices = choices_val.as_array().ok_or(Error::Protocol)?;
        if choices.is_empty() {
            return Ok(());
        }
        if choices.len() != 1 || choices[0]["index"] != 0 || self.finish_reason.is_some() {
            return Err(Error::Protocol);
        }
        let c = &choices[0];
        let d = &c["delta"];
        if let Some(text) = d["content"].as_str() {
            let safe = self.text.push(text, &[self.secret]);
            if !safe.is_empty() {
                self.reply.text.push_str(&safe);
                let _ = events.send(ProviderEvent::Text(safe));
            }
        }
        if let Some(thought) = d["reasoning_content"].as_str() {
            let safe = self.reasoning.push(thought, &[self.secret]);
            if !safe.is_empty() {
                self.reply.reasoning.push_str(&safe);
                let _ = events.send(ProviderEvent::Reasoning(safe));
            }
        }
        // Partial text has already been streamed. Fail the request before the
        // host can persist a normal reply or execute even valid-looking tools.
        self.finish_reason = match c["finish_reason"].as_str() {
            None if c["finish_reason"].is_null() => None,
            Some("") => None,
            Some("stop") => Some(Finish::Stop),
            Some("tool_calls") => Some(Finish::ToolCalls),
            Some("length") => {
                return Err(Error::Refused(
                    "provider truncated the response (finish_reason: length)".into(),
                ))
            }
            Some("content_filter") => {
                return Err(Error::Refused(
                    "provider filtered the response (finish_reason: content_filter)".into(),
                ))
            }
            _ => return Err(Error::Protocol),
        };
        // Only the native tool_calls wire format is assembled below. A legacy
        // function_call delta must never disappear into an ordinary answer.
        if !d["function_call"].is_null() {
            return Err(Error::Protocol);
        }
        if !d["tool_calls"].is_null() {
            let parts = d["tool_calls"].as_array().ok_or(Error::Protocol)?;
            for p in parts {
                let index = p["index"]
                    .as_u64()
                    .filter(|i| *i < 64)
                    .ok_or(Error::Protocol)? as u32;
                if p["type"].as_str().is_some_and(|t| t != "function") {
                    return Err(Error::Protocol);
                }
                let call = self.calls.entry(index).or_default();
                if let Some(id) = p["id"].as_str().filter(|s| !s.is_empty()) {
                    if call.id.is_empty() {
                        call.id.push_str(id);
                    } else if call.id != id {
                        if id.starts_with(&call.id) {
                            call.id = id.to_owned();
                        } else {
                            call.id.push_str(id);
                        }
                    }
                }
                if let Some(name) = p["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                    if call.name.is_empty() {
                        call.name.push_str(name);
                    } else if call.name != name {
                        if name.starts_with(&call.name) {
                            call.name = name.to_owned();
                        } else {
                            call.name.push_str(name);
                        }
                    }
                }
                if let Some(arguments) = p["function"].get("arguments") {
                    let arguments = arguments.as_str().ok_or(Error::Protocol)?;
                    call.arguments.get_or_insert_default().push_str(arguments);
                }
            }
        }
        Ok(())
    }
    fn finish(mut self, events: &broadcast::Sender<ProviderEvent>) -> Result<HubReply> {
        // [DONE] ends transport, not necessarily a complete response.
        // Validate finish_reason before flushing any buffered tail text.
        match self.finish_reason {
            Some(Finish::Stop) if self.calls.is_empty() => {}
            Some(Finish::ToolCalls) if !self.calls.is_empty() => {}
            _ => return Err(Error::Protocol),
        }
        let mut ids = HashSet::new();
        let mut tool_deltas = Vec::new();
        for (index, parts) in self.calls {
            // Some providers send an explicit empty string for no arguments;
            // a missing argument stream is not equivalent to a no-arg call.
            let mut raw_arguments = parts.arguments.ok_or(Error::Protocol)?;
            if raw_arguments.trim().is_empty() {
                raw_arguments = "{}".into();
            }
            // A tool call is an action, not display text. Never rewrite a
            // credential-bearing action or emit partial (still escaped) JSON.
            let parsed_arguments: Value =
                serde_json::from_str(&raw_arguments).map_err(|_| Error::Protocol)?;
            if index as usize != self.reply.calls.len()
                || parts.id.trim().is_empty()
                || parts.name.trim().is_empty()
                || !ids.insert(parts.id.clone())
                || !parsed_arguments.is_object()
                || parts.id.contains(self.secret)
                || parts.name.contains(self.secret)
                || raw_arguments.contains(self.secret)
                || contains_secret(&parsed_arguments, &[self.secret])
            {
                return Err(Error::Protocol);
            }
            tool_deltas.push((index, raw_arguments.clone()));
            self.reply.calls.push(ToolCall {
                id: parts.id,
                kind: "function".into(),
                function: FunctionCall {
                    name: parts.name,
                    arguments: raw_arguments,
                },
            });
        }
        let text = self.text.finish(&[self.secret]);
        if self.finish_reason == Some(Finish::Stop)
            && self.reply.text.trim().is_empty()
            && text.trim().is_empty()
        {
            return Err(Error::Protocol);
        }
        for (index, arguments) in tool_deltas {
            let _ = events.send(ProviderEvent::ToolDelta { index, arguments });
        }
        if !text.is_empty() {
            self.reply.text.push_str(&text);
            let _ = events.send(ProviderEvent::Text(text));
        }
        let thought = self.reasoning.finish(&[self.secret]);
        if !thought.is_empty() {
            self.reply.reasoning.push_str(&thought);
            let _ = events.send(ProviderEvent::Reasoning(thought));
        }
        Ok(self.reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{assemble, ChatMessage, Role};
    use axum::{
        body::Body,
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Redirect},
        routing::post,
        Json, Router,
    };
    use std::convert::Infallible;

    struct FakeCredential;
    impl Credentials for FakeCredential {
        fn read(&self, _: &CredentialBinding) -> Result<Zeroizing<String>> {
            Ok(Zeroizing::new("fixture-bearer-value".into()))
        }
    }

    // Drive the public provider with real HTTP framing, UTF-8 byte splits and
    // decoded logical deltas. Nothing contacts an actual vendor or keyring.
    async fn redaction_reply(
        status: StatusCode,
        body: String,
    ) -> (Result<HubReply>, Vec<ProviderEvent>) {
        let (url, server) = fake_server(Router::new().route(
            "/v1/chat/completions",
            post(move || async move {
                let chunks = body
                    .as_bytes()
                    .chunks(3)
                    .map(|s| Ok::<_, Infallible>(s.to_vec()))
                    .collect::<Vec<_>>();
                (
                    status,
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    Body::from_stream(futures_util::stream::iter(chunks)),
                )
            }),
        ))
        .await;
        let provider = ApiHubProvider::new(
            "test",
            &url,
            "fixture",
            vec!["model".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        let (tx, mut rx) = broadcast::channel(32);
        let reply = provider.complete(request("model"), tx).await;
        server.abort();
        let mut events = vec![];
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        (reply, events)
    }

    #[tokio::test]
    async fn r31_stream_and_http_errors_are_bounded_host_diagnostics() {
        for (status,body) in [
            (StatusCode::OK, "data: {\"error\":{\"code\":429,\"message\":\"fixture-\\u0062earer-value should never appear\"}}\n\n".into()),
            (StatusCode::TOO_MANY_REQUESTS, format!("{}fixture-bearer-value", "x".repeat(247))),
            (StatusCode::TOO_MANY_REQUESTS, format!("{{\"unknown\":\"fixture-bearer-value{}\"}}", "x".repeat(4096))),
        ] {
            let (result, events) = redaction_reply(status,body).await;
            let error = result.unwrap_err();
            assert!(matches!(error, Error::Http {status:429,..}));
            assert!(!error.to_string().contains("fixture-"));
            assert!(error.to_string().contains("rate limit hit"));
            assert!(events.is_empty());
        }
    }

    #[tokio::test]
    async fn r31_decoded_streams_are_filtered_before_events_and_replay() {
        let frame = |d: Value, reason: Value| {
            format!(
                "data: {}\n\n",
                json!({"choices":[{"index":0,"delta":d,"finish_reason":reason}]})
            )
        };
        let packet = frame(
            json!({"content":"前 fixture-be","reasoning_content":"why fixture-"}),
            Value::Null,
        ) + &frame(
            json!({"content":"arer-value 后","reasoning_content":"bearer-value ok"}),
            json!("stop"),
        ) + "data: [DONE]\n\n";
        let interrupted = frame(
            json!({"content":"other fixture-bear","reasoning_content":"fixture-"}),
            Value::Null,
        );
        let ((result, events), (broken, interrupted_events)) = tokio::join!(
            redaction_reply(StatusCode::OK, packet),
            redaction_reply(StatusCode::OK, interrupted)
        );
        let reply = result.unwrap();
        assert_eq!(reply.text, "前 [redacted] 后");
        assert_eq!(reply.reasoning, "why [redacted] ok");
        assert_eq!(
            events
                .iter()
                .filter_map(|e| match e {
                    ProviderEvent::Text(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect::<String>(),
            reply.text
        );
        assert_eq!(
            events
                .iter()
                .filter_map(|e| match e {
                    ProviderEvent::Reasoning(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect::<String>(),
            reply.reasoning
        );
        assert!(matches!(broken, Err(Error::Protocol)));
        assert_eq!(
            interrupted_events,
            vec![ProviderEvent::Text("other ".into())]
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        let store = Store::open(&path).unwrap();
        let (session, _) = store.project_hub("repo", "hub").unwrap();
        store
            .hub_enqueue(&session, "first", "fixture input")
            .unwrap();
        let turn = store.hub_claim(&session, "host", "boot").unwrap().unwrap();
        store.hub_authorize(turn.id, None).unwrap();
        let mut replay = ChatMessage::text(Role::Assistant, &reply.text);
        replay.reasoning_content = Some(reply.reasoning.clone());
        store
            .hub_finish_api(
                turn,
                polyclave_store::HubCompletion {
                    text: reply.text,
                    reasoning: Some(reply.reasoning),
                    ..Default::default()
                },
                json!([replay]),
            )
            .unwrap();
        drop(store);
        let store = Store::open(path).unwrap();
        let messages = store.hub_messages(&session).unwrap();
        assert_eq!(messages.last().unwrap().text, "前 [redacted] 后");
        store
            .read(|db| {
                let transcript: String =
                    db.query_row("SELECT transcript_json FROM hub_api_replay", [], |r| {
                        r.get(0)
                    })?;
                let events: String = db.query_row(
                    "SELECT group_concat(payload_json) FROM change_log",
                    [],
                    |r| r.get(0),
                )?;
                for output in [events, transcript] {
                    assert!(output.contains("why [redacted] ok"));
                    assert!(!output.contains("fixture-bearer"));
                }
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn r31_tool_input_is_decoded_and_checked_before_any_tool_delta() {
        for argument in [
            r#"{"dir":"fixture-bearer-value"}"#,
            r#"{"dir":"fixture-\u0062earer-value"}"#,
            r#"{"fixture-bearer-value":1}"#,
        ] {
            let (left, right) = argument.split_at(13);
            let mut packet = String::new();
            for (part, finish) in [(left, Value::Null), (right, json!("tool_calls"))] {
                let call = json!({"index":0,"id":"call","function":{"name":"list_repo_files","arguments":part}});
                let frame = json!({"choices":[{"index":0,"delta":{"tool_calls":[call]},"finish_reason":finish}]});
                packet.push_str(&format!("data: {frame}\n\n"));
            }
            packet.push_str("data: [DONE]\n\n");
            let (reply, events) = redaction_reply(StatusCode::OK, packet).await;
            assert!(reply.is_err());
            assert!(events.is_empty());
        }
    }

    async fn llm(headers: HeaderMap, Json(body): Json<Value>) -> impl IntoResponse {
        assert_eq!(headers["authorization"], "Bearer fixture-bearer-value");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "hello");
        assert_eq!(body["tools"][0]["function"]["name"], "list_repo_files");
        let mut packet = Vec::new();
        for frame in [
            json!({"choices":[{"index":0,"delta":{"reasoning_content":"考察","content":"Hello "}}]}),
            json!({"choices":[{"index":0,"delta":{"content":"world","tool_calls":[{"index":0,"id":"c1","type":"function","function":{"name":"list_repo_files","arguments":"{\"dir\":"}}]}}]}),
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"src\"}"}}]},"finish_reason":"tool_calls"}]}),
            json!({"choices":[],"usage":{"total_tokens":3}}),
        ] {
            packet.extend(format!("data: {frame}\r\n\r\n").bytes());
        }
        packet.extend(b"data: [DONE]\r\n\r\n");
        let chunks = packet
            .chunks(3)
            .map(|b| Ok::<_, Infallible>(b.to_vec()))
            .collect::<Vec<_>>();
        (
            [(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")],
            Body::from_stream(futures_util::stream::iter(chunks)),
        )
    }
    fn request(model: &str) -> HubRequest {
        HubRequest {
            model: model.into(),
            reasoning_effort: None,
            messages: vec![
                ChatMessage::text(Role::System, "system"),
                ChatMessage::text(Role::User, "hello"),
            ],
            tools: vec![
                json!({"type":"function","function":{"name":"list_repo_files","parameters":{"type":"object"}}}),
            ],
        }
    }
    async fn fake_server(router: Router) -> (String, tokio::task::JoinHandle<std::io::Result<()>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        (
            format!("http://{addr}/v1/"),
            tokio::spawn(async move { axum::serve(listener, router).await }),
        )
    }

    async fn stream_result(body: Body) -> (Result<HubReply>, Vec<ProviderEvent>) {
        let response = Arc::new(std::sync::Mutex::new(Some(body)));
        let (url, task) = fake_server(Router::new().route(
            "/v1/chat/completions",
            post(move || async move {
                let body = response.lock().unwrap().take().expect("no automatic retry");
                ([(header::CONTENT_TYPE, "text/event-stream")], body)
            }),
        ))
        .await;
        let provider = ApiHubProvider::new(
            "fake",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let result = provider.complete(request("model"), tx).await;
        task.abort();
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        (result, events)
    }

    fn frame(delta: Value, reason: Value) -> String {
        let data = json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
        format!("data: {data}\n\n")
    }

    #[tokio::test]
    async fn incomplete_finishes_keep_streamed_text_but_never_release_a_reply_or_tools() {
        let call = json!({"tool_calls":[{"index":0,"id":"call_1","type":"function",
            "function":{"name":"memory_brief","arguments":""}}]});
        for reason in ["length", "content_filter"] {
            for delta in [json!({"content":"partial"}), call.clone()] {
                let packet = frame(delta.clone(), json!(""))
                    + &frame(delta.clone(), json!(reason))
                    + "data: {\"usage\":{\"total_tokens\":10}}\n\ndata: [DONE]\n\n";
                let (result, events) = stream_result(packet.into()).await;
                assert!(
                    matches!(result, Err(Error::Refused(ref msg)) if msg.contains(reason)),
                    "{reason}: {result:?}"
                );
                assert!(!events.contains(&ProviderEvent::Finished));
                if delta.get("content").is_some() {
                    assert_eq!(events, vec![ProviderEvent::Text("partial".into()); 2]);
                }
            }
        }
    }

    #[tokio::test]
    async fn stream_requires_matching_finish_and_complete_tool_calls_before_done() {
        let partial = frame(json!({"content":"partial"}), Value::Null);
        let stop = frame(json!({}), json!("stop"));
        let done = "data: [DONE]\n\n";
        let (result, events) = stream_result((partial.clone() + &stop + done).into()).await;
        assert_eq!(result.unwrap().text, "partial");
        assert_eq!(
            events,
            [
                ProviderEvent::Text("partial".into()),
                ProviderEvent::Finished
            ]
        );
        let tool = |args: Value| {
            json!({"tool_calls":[{"index":0,"id":"c1",
            "function":{"name":"list_repo_files","arguments":args}}]})
        };
        let mut sparse = tool(json!("{}"));
        sparse["tool_calls"][0]["index"] = json!(1);
        let incomplete =
            json!({"tool_calls":[{"index":0,"id":"c1","function":{"name":"list_repo_files"}}]});
        for ending in [
            done.to_owned(),
            stop.clone(),
            stop.clone() + &stop + done,
            frame(json!({}), json!("unknown")) + done,
            frame(json!({}), json!("function_call")) + done,
            frame(json!({}), json!("tool_calls")) + done,
            frame(tool(json!("{}")), json!("stop")) + done,
            frame(tool(json!("{")), json!("tool_calls")) + done,
            frame(tool(Value::Null), json!("tool_calls")) + done,
            frame(incomplete, json!("tool_calls")) + done,
            frame(sparse, json!("tool_calls")) + done,
            frame(
                json!({"function_call":{"name":"list_repo_files"}}),
                json!("stop"),
            ) + done,
        ] {
            let (result, events) = stream_result((partial.clone() + &ending).into()).await;
            assert!(result.is_err(), "{ending}: {result:?}");
            assert_eq!(events.first(), Some(&ProviderEvent::Text("partial".into())));
            assert!(!events.contains(&ProviderEvent::Finished));
        }
        let (result, events) = stream_result((stop + done).into()).await;
        assert!(matches!(result, Err(Error::Protocol)));
        assert!(events.is_empty());

        let interrupted = Body::from_stream(futures_util::stream::iter([
            Ok(partial),
            Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
        ]));
        let (result, events) = stream_result(interrupted).await;
        assert!(matches!(result, Err(Error::Transport)), "{result:?}");
        assert!(!events.contains(&ProviderEvent::Finished));
    }

    #[tokio::test]
    async fn fake_llm_streams_reasoning_and_native_tool_calls_across_packet_boundaries() {
        let (url, task) = fake_server(Router::new().route("/v1/chat/completions", post(llm))).await;
        let p = ApiHubProvider::new(
            "fake",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        assert!(matches!(
            p.complete(request("not-allowlisted"), tx.clone()).await,
            Err(Error::Profile)
        ));
        let reply = p.complete(request("model"), tx).await.unwrap();
        assert_eq!(reply.reasoning, "考察");
        assert_eq!(reply.text, "Hello world");
        assert_eq!(reply.calls.len(), 1);
        assert_eq!(reply.calls[0].function.arguments, r#"{"dir":"src"}"#);
        assert_eq!(rx.try_recv().unwrap(), ProviderEvent::Text("Hello ".into()));
        assert_eq!(
            rx.try_recv().unwrap(),
            ProviderEvent::Reasoning("考察".into())
        );
        let mut count = 0;
        while let Ok(event) = rx.try_recv() {
            if event == ProviderEvent::Finished {
                count += 1;
            }
        }
        assert_eq!(count, 1);
        task.abort();
    }

    #[tokio::test]
    async fn redirects_never_receive_a_second_request_and_truncation_never_finishes() {
        let (url, task) = fake_server(
            Router::new()
                .route(
                    "/v1/chat/completions",
                    post(|| async { Redirect::temporary("/redirect") }),
                )
                .route(
                    "/redirect",
                    post(|| async {
                        panic!("redirect was followed");
                        #[allow(unreachable_code)]
                        StatusCode::OK
                    }),
                ),
        )
        .await;
        let p = ApiHubProvider::new(
            "fake",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        assert!(matches!(
            p.complete(request("model"), tx.clone()).await,
            Err(Error::Http { status: 307, .. })
        ));
        assert!(rx.try_recv().is_err());
        task.abort();

        let (url, task) = fake_server(Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    "data: [DONE]\n\n",
                )
            }),
        ))
        .await;
        let p = ApiHubProvider::new(
            "fake",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        assert!(matches!(
            p.complete(request("model"), tx).await,
            Err(Error::Protocol)
        ));
        assert!(rx.try_recv().is_err());
        task.abort();
    }

    #[tokio::test]
    async fn api_default_is_stable_across_load_orders_and_explicit_models_still_win() {
        async fn echo_model(Json(body): Json<Value>) -> impl IntoResponse {
            let frame = json!({"choices":[{"index":0,"delta":{"content":body["model"]},"finish_reason":"stop"}]});
            (
                [(header::CONTENT_TYPE, "text/event-stream")],
                format!("data: {frame}\n\ndata: [DONE]\n\n"),
            )
        }
        let (url, task) =
            fake_server(Router::new().route("/v1/chat/completions", post(echo_model))).await;
        let (tx, _) = broadcast::channel(16);
        for models in [
            ["beta", "alpha", "gamma"],
            ["gamma", "beta", "alpha"],
            ["alpha", "gamma", "beta"],
        ] {
            let provider = ApiHubProvider::new(
                "fake",
                &url,
                "test",
                models.into_iter().map(String::from).collect(),
                Arc::new(FakeCredential),
                true,
            )
            .unwrap();
            for (requested, expected) in [
                ("default", "alpha"),
                ("gamma", "gamma"),
                ("", "alpha"),
                ("beta", "beta"),
            ] {
                let reply = provider
                    .complete(request(requested), tx.clone())
                    .await
                    .unwrap();
                assert_eq!(
                    reply.text, expected,
                    "request: {requested:?}, models: {models:?}"
                );
            }
            assert!(matches!(
                provider.complete(request("unknown"), tx.clone()).await,
                Err(Error::Profile)
            ));
        }
        task.abort();
    }

    #[test]
    fn prefix_is_stable_and_the_key_identity_is_endpoint_bound() {
        let input = ChatMessage::text(Role::User, "current");
        let assistant = ChatMessage::text(Role::Assistant, "prior");
        let result = assemble(
            "system",
            &[],
            "summary",
            std::slice::from_ref(&assistant),
            &json!({"status":"running"}),
            input.clone(),
        )
        .unwrap();
        assert_eq!(result.len(), 5);
        assert!(result[0].content.contains("<project_memory_brief>"));
        assert!(result[1].content.contains("summary"));
        assert_eq!(result[2], assistant);
        assert!(result[3].content.contains("running"));
        assert_eq!(result[4], input);
        let key =
            |url| CredentialBinding::bound("one", "account", &Url::parse(url).unwrap()).service;
        assert_ne!(
            key("https://one.example.invalid/v1"),
            key("https://two.example.invalid/v1")
        );
        assert_ne!(
            key("https://one.example.invalid/v1"),
            key("https://one.example.invalid/v2")
        );
    }
    #[tokio::test]
    async fn later_flash_call_replays_reasoning_from_the_durable_first_turn() {
        use crate::provider::restore_api_history;
        use polyclave_store::HubCompletion;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flash.db");
        let store = Store::open(&path).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "
                INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                    VALUES('flash','Flash','openai_compat','[]','now');
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                    VALUES('hub','Hub','hub','repo','flash','deepseek-flash','now');",
                )?;
                Ok(())
            })
            .unwrap();
        async fn endpoint(Json(v): Json<Value>) -> impl IntoResponse {
            let second = v["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["content"] == "continue");
            assert!(v["tools"].is_array());
            let prior = v["messages"].as_array().unwrap().iter().any(|m| {
                m["role"] == "assistant"
                    && m["content"] == "first answer"
                    && m["reasoning_content"] == "recorded prior reasoning"
            });
            if second && !prior {
                return (
                    StatusCode::BAD_REQUEST,
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    String::new(),
                );
            }
            let data = if second {
                json!({"content":"second answer"})
            } else {
                json!({"content":"first answer","reasoning_content":"recorded prior reasoning"})
            };
            let frame = json!({"choices":[{"index":0,"delta":data,"finish_reason":"stop"}]});
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/event-stream")],
                format!("data: {frame}\n\ndata: [DONE]\n\n"),
            )
        }
        let (url, server) =
            fake_server(Router::new().route("/v1/chat/completions", post(endpoint))).await;
        let p = ApiHubProvider::new(
            "flash",
            &url,
            "test",
            vec!["deepseek-flash".into()],
            Arc::new(FakeCredential),
            true,
        )
        .unwrap();
        let (events, _) = broadcast::channel(8);
        store.hub_enqueue("hub", "one", "begin").unwrap();
        let turn = store.hub_claim("hub", "fixture", "boot").unwrap().unwrap();
        store.hub_authorize(turn.id, None).unwrap();
        let reply = p
            .complete(request("deepseek-flash"), events.clone())
            .await
            .unwrap();
        assert!(reply.calls.is_empty());
        let mut message = ChatMessage::text(Role::Assistant, &reply.text);
        message.reasoning_content = Some(reply.reasoning.clone());
        store
            .hub_finish_api(
                turn,
                HubCompletion {
                    text: reply.text,
                    reasoning: Some(reply.reasoning),
                    ..Default::default()
                },
                json!([message]),
            )
            .unwrap();
        drop(store);
        let store = Store::open(path).unwrap();
        store.hub_enqueue("hub", "two", "continue").unwrap();
        let turn = store.hub_claim("hub", "fixture", "boot").unwrap().unwrap();
        let history = restore_api_history(
            store
                .hub_api_history("hub", "flash", turn.input.id)
                .unwrap(),
            true,
        )
        .unwrap();
        let cross = restore_api_history(
            store
                .hub_api_history("hub", "other", turn.input.id)
                .unwrap(),
            false,
        )
        .unwrap();
        assert!(cross.iter().all(|item| item.reasoning_content.is_none()));
        let mut second = request("deepseek-flash");
        second.messages = history;
        second
            .messages
            .push(ChatMessage::text(Role::User, "continue"));
        assert_eq!(
            p.complete(second, events).await.unwrap().text,
            "second answer"
        );
        assert!(store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .all(|m| m.metadata.is_none()));
        server.abort();
    }

    #[tokio::test]
    async fn sse_handles_repeated_tool_metadata_empty_args_usage_only_frames_and_http_errors() {
        async fn compat_llm(Json(body): Json<Value>) -> impl IntoResponse {
            assert_eq!(body["stream_options"]["include_usage"], true);
            let frames = [
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"memory_brief","arguments":""}}]},"finish_reason":""}]}),
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"memory_brief","arguments":""}}]},"finish_reason":"tool_calls"}]}),
                json!({"usage":{"total_tokens":10,"prompt_tokens":6,"completion_tokens":4}}),
            ];
            let mut packet = String::new();
            for f in frames {
                packet.push_str(&format!("data: {f}\n\n"));
            }
            packet.push_str("data: [DONE]\n\n");
            (
                [(header::CONTENT_TYPE, " Text/Event-Stream ; charset=utf-8")],
                packet,
            )
        }
        let (url, task) =
            fake_server(Router::new().route("/v1/chat/completions", post(compat_llm))).await;
        let p = ApiHubProvider::new(
            "compat",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            false,
        )
        .unwrap();
        let (tx, _) = broadcast::channel(16);
        let reply = p.complete(request("model"), tx.clone()).await.unwrap();
        assert_eq!(reply.calls.len(), 1);
        assert_eq!(reply.calls[0].id, "call_1");
        assert_eq!(reply.calls[0].function.name, "memory_brief");
        assert_eq!(reply.calls[0].function.arguments, "{}");
        assert_eq!(reply.usage.as_ref().unwrap()["total_tokens"], 10);
        task.abort();

        let (err_url, err_task) = fake_server(Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({"error":{"message":"rate limit hit"}})),
                )
            }),
        ))
        .await;
        let p = ApiHubProvider::new(
            "compat",
            &err_url,
            "test",
            vec!["model".into()],
            Arc::new(FakeCredential),
            false,
        )
        .unwrap();
        match p.complete(request("model"), tx).await {
            Err(Error::Http { status, detail }) => {
                assert_eq!(status, 429);
                assert!(detail.contains("rate limit hit"));
            }
            other => panic!("expected Http 429, got {other:?}"),
        }
        err_task.abort();
    }

    #[tokio::test]
    async fn before_send_runs_only_after_profile_and_credential_checks_and_blocks_send_on_error() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct SwitchCredential(Arc<AtomicBool>);
        impl Credentials for SwitchCredential {
            fn read(&self, _: &CredentialBinding) -> Result<Zeroizing<String>> {
                if self.0.load(Ordering::Acquire) {
                    Ok(Zeroizing::new("fixture-bearer-value".into()))
                } else {
                    Err(Error::Credential)
                }
            }
        }

        let order = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
        let http_hits = Arc::new(AtomicUsize::new(0));
        let server_mode = Arc::new(AtomicUsize::new(0));
        let (url, server) = fake_server(Router::new().route(
            "/v1/chat/completions",
            post({
                let order = order.clone();
                let http_hits = http_hits.clone();
                let server_mode = server_mode.clone();
                move || {
                    let order = order.clone();
                    let http_hits = http_hits.clone();
                    let server_mode = server_mode.clone();
                    async move {
                        order.lock().unwrap().push("http");
                        http_hits.fetch_add(1, Ordering::AcqRel);
                        if server_mode.load(Ordering::Acquire) == 0 {
                            (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                [(header::CONTENT_TYPE, "text/event-stream")],
                                String::new(),
                            )
                        } else {
                            let truncated = frame(json!({"content":"partial"}), json!("length"))
                                + "data: [DONE]\n\n";
                            (
                                StatusCode::OK,
                                [(header::CONTENT_TYPE, "text/event-stream")],
                                truncated,
                            )
                        }
                    }
                }
            }),
        ))
        .await;

        let cred_ok = Arc::new(AtomicBool::new(false));
        let hook_calls = Arc::new(AtomicUsize::new(0));
        let fail_hook = Arc::new(AtomicBool::new(false));
        let provider = ApiHubProvider::new(
            "fake",
            &url,
            "test",
            vec!["model".into()],
            Arc::new(SwitchCredential(cred_ok.clone())),
            true,
        )
        .unwrap()
        .with_before_send(Arc::new({
            let order = order.clone();
            let hook_calls = hook_calls.clone();
            let fail_hook = fail_hook.clone();
            move || {
                order.lock().unwrap().push("hook");
                hook_calls.fetch_add(1, Ordering::AcqRel);
                if fail_hook.load(Ordering::Acquire) {
                    Err(Error::Store)
                } else {
                    Ok(())
                }
            }
        }));
        let (tx, _) = broadcast::channel(8);

        // Profile check fails before hook or HTTP request.
        assert!(matches!(
            provider
                .complete(request("missing-model"), tx.clone())
                .await,
            Err(Error::Profile)
        ));
        assert_eq!(hook_calls.load(Ordering::Acquire), 0);
        assert_eq!(http_hits.load(Ordering::Acquire), 0);

        // Credential check fails before hook or HTTP request.
        assert!(matches!(
            provider.complete(request("model"), tx.clone()).await,
            Err(Error::Credential)
        ));
        assert_eq!(hook_calls.load(Ordering::Acquire), 0);
        assert_eq!(http_hits.load(Ordering::Acquire), 0);

        // Hook failure prevents the HTTP request from leaving the host.
        cred_ok.store(true, Ordering::Release);
        fail_hook.store(true, Ordering::Release);
        assert!(matches!(
            provider.complete(request("model"), tx.clone()).await,
            Err(Error::Store)
        ));
        assert_eq!(hook_calls.load(Ordering::Acquire), 1);
        assert_eq!(http_hits.load(Ordering::Acquire), 0);

        // Real HTTP error runs hook strictly before the request reaches the server.
        fail_hook.store(false, Ordering::Release);
        order.lock().unwrap().clear();
        assert!(matches!(
            provider.complete(request("model"), tx.clone()).await,
            Err(Error::Http { status: 500, .. })
        ));
        assert_eq!(*order.lock().unwrap(), vec!["hook", "http"]);
        assert_eq!(http_hits.load(Ordering::Acquire), 1);

        // Post-send Error::Refused (finish_reason: length) also ran the hook first.
        server_mode.store(1, Ordering::Release);
        order.lock().unwrap().clear();
        assert!(matches!(
            provider.complete(request("model"), tx).await,
            Err(Error::Refused(_))
        ));
        assert_eq!(*order.lock().unwrap(), vec!["hook", "http"]);
        assert_eq!(http_hits.load(Ordering::Acquire), 2);

        server.abort();
    }
}
