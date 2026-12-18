//! Private material comes from this launch only. Never re-read credentials,
//! or share undecided output between turns, providers or logical channels.
use serde_json::Value;
use std::{ffi::OsString, sync::Arc};

const MASK: &str = "[redacted]";
pub const MAX_SECRET_BYTES: usize = 16 * 1024;

fn env_secret_values(env: &[(OsString, OsString)], values: &mut Vec<String>) -> Option<()> {
    for (name, value) in env {
        if (name == "ANTHROPIC_API_KEY" || name == "CLAUDE_CODE_OAUTH_TOKEN") && !value.is_empty() {
            let secret = value.to_str()?;
            if secret.len() > MAX_SECRET_BYTES {
                return None;
            }
            values.push(secret.to_owned());
        }
    }
    Some(())
}

/// Both CLI collectors and their MCP endpoint protect the same launch values.
pub fn launch_secrets(token: &str, env: &[(OsString, OsString)]) -> Option<Arc<[String]>> {
    if token.is_empty() || token.len() > MAX_SECRET_BYTES {
        return None;
    }
    let mut values = vec![token.to_owned()];
    env_secret_values(env, &mut values)?;
    Some(values.into())
}

/// One-shot CLIs have no MCP turn token, but still protect any launch
/// credentials passed in their environment.
pub fn env_launch_secrets(env: &[(OsString, OsString)]) -> Option<Arc<[String]>> {
    let mut values = Vec::new();
    env_secret_values(env, &mut values)?;
    Some(values.into())
}

pub fn contains_secret(value: &Value, secrets: &[impl AsRef<str>]) -> bool {
    let matches = |s: &str| secrets.iter().any(|v| s.contains(v.as_ref()));
    match value {
        Value::String(s) => matches(s),
        Value::Array(items) => items.iter().any(|v| contains_secret(v, secrets)),
        Value::Object(fields) => fields
            .iter()
            .any(|(k, v)| matches(k) || contains_secret(v, secrets)),
        _ => false,
    }
}

/// Holds only a possible prefix of a launch credential. Dropping a cancelled
/// stream discards that prefix. Only a confirmed normal end may release it.
#[derive(Default)]
pub struct Redactor {
    pending: Vec<u8>,
    headers: bool,
    hiding_bearer: bool,
}
impl Redactor {
    // Do not treat the word "bearer" in ordinary conversation as a header.
    pub fn for_diagnostics() -> Self {
        Self {
            headers: true,
            ..Self::default()
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn push(&mut self, text: &str, secrets: &[impl AsRef<str>]) -> String {
        // A prefix of a valid UTF-8 credential ending at the end of a decoded
        // string must start and end on character boundaries.
        String::from_utf8(self.push_bytes(text.as_bytes(), secrets)).expect("decoded stream")
    }

    pub fn push_bytes(&mut self, chunk: &[u8], secrets: &[impl AsRef<str>]) -> Vec<u8> {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(chunk);
        let mut rest = bytes.as_slice();
        let mut clean = Vec::with_capacity(rest.len());
        while !rest.is_empty() {
            if self.headers {
                const PREFIX: &[u8] = b"Bearer ";
                if self.hiding_bearer {
                    if !rest[0].is_ascii_whitespace()
                        && !matches!(rest[0], b'"' | b'\'' | b',' | b';')
                    {
                        rest = &rest[1..];
                        continue;
                    }
                    self.hiding_bearer = false;
                }
                if rest.len() < PREFIX.len() && rest.eq_ignore_ascii_case(&PREFIX[..rest.len()]) {
                    self.pending.extend_from_slice(rest);
                    return clean;
                }
                if rest
                    .get(..PREFIX.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(PREFIX))
                {
                    clean.extend_from_slice(b"Bearer [redacted]");
                    rest = &rest[PREFIX.len()..];
                    self.hiding_bearer = true;
                    continue;
                }
            }
            let mut matched = 0;
            for value in secrets {
                let candidate = value.as_ref().as_bytes();
                if candidate.len() > rest.len() && candidate.starts_with(rest) {
                    self.pending.extend_from_slice(rest);
                    return clean;
                }
                if rest.starts_with(candidate) {
                    matched = matched.max(candidate.len());
                }
            }
            if matched > 0 {
                clean.extend_from_slice(MASK.as_bytes());
                rest = &rest[matched..];
            } else {
                clean.push(rest[0]);
                rest = &rest[1..];
            }
        }
        clean
    }

    pub fn finish(&mut self, secrets: &[impl AsRef<str>]) -> String {
        let mut tail = String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned();
        // A pending prefix of one credential can contain a shorter credential.
        for secret in secrets {
            tail = tail.replace(secret.as_ref(), MASK);
        }
        tail
    }
}

/// Redact a complete value, such as a short label. Unlike [`diagnostic`],
/// a tail that only looks like the start of a secret is the end of the
/// value, not a cut-off secret, so it is kept.
pub fn redact_complete(raw: &str, secrets: &[String]) -> String {
    let mut filter = Redactor::for_diagnostics();
    let mut safe = filter.push(raw, secrets);
    safe.push_str(&filter.finish(secrets));
    safe
}

/// This diagnostic may have ended at a read limit, an error, or a failed
/// process exit. Hide any unresolved tail, then apply presentation limits.
pub fn diagnostic(raw: &str, secrets: &[String]) -> String {
    let mut filter = Redactor::for_diagnostics();
    let mut safe = filter.push(raw, secrets);
    if filter.has_pending() {
        safe.push_str(MASK);
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_complete_keeps_a_tail_that_only_starts_a_secret() {
        let secrets = ["tok-123".to_owned()];
        assert_eq!(
            redact_complete("write_file (edit)", &secrets),
            "write_file (edit)"
        );
        assert_eq!(redact_complete("edit", &secrets), "edit");
        assert_eq!(redact_complete("x tok-123 y", &secrets), "x [redacted] y");
        assert_eq!(redact_complete("ends tok-123", &secrets), "ends [redacted]");
    }

    #[test]
    fn r31_diagnostics_hide_headers_across_read_and_display_limits() {
        let secrets = ["marker-123".to_owned()];
        let mut filter = Redactor::for_diagnostics();
        let mut out = filter.push("failed: BeA", &secrets);
        out.push_str(&filter.push("rer synthetic-", &secrets));
        out.push_str(&filter.push("test; remaining", &secrets));
        assert_eq!(out, "failed: Bearer [redacted]; remaining");
        let text = diagnostic(&format!("{}marker-123", "x".repeat(508)), &secrets);
        assert!(!text[..512].contains("mark"));
        assert!(launch_secrets(
            "m",
            &[(
                "ANTHROPIC_API_KEY".into(),
                "x".repeat(MAX_SECRET_BYTES + 1).into()
            )]
        )
        .is_none());
    }

    #[test]
    fn r31_independent_channels_utf8_all_byte_splits_and_error_tails() {
        let secrets = ["synthetic-雪", "synthetic-雪-end"];
        let input = "正常 synthetic-雪-end 后";
        for split in 0..=input.len() {
            let mut a = Redactor::default();
            let mut b = Redactor::default();
            let mut out = a.push_bytes(&input.as_bytes()[..split], &secrets);
            assert!(a.pending.len() < secrets[1].len());
            assert_eq!(b.push("unrelated s", &secrets), "unrelated ");
            out.extend(a.push_bytes(&input.as_bytes()[split..], &secrets));
            out.extend(a.finish(&secrets).bytes());
            assert_eq!(out, "正常 [redacted] 后".as_bytes());
            assert_eq!(b.finish(&secrets), "s");
        }
        assert_eq!(
            diagnostic("error synthetic-", &["synthetic-雪".into()]),
            "error [redacted]"
        );
        let mut stream = Redactor::default();
        assert_eq!(stream.push("synthetic-雪", &secrets), "");
        assert_eq!(stream.finish(&secrets), "[redacted]");
    }

    #[test]
    fn r31_env_launch_secrets_extracts_launch_credentials_and_rejects_oversized() {
        assert!(env_launch_secrets(&[]).unwrap().is_empty());
        assert_eq!(
            env_launch_secrets(&[
                ("HOME".into(), "/tmp/fixture".into()),
                ("CLAUDE_CODE_OAUTH_TOKEN".into(), "syn-oauth".into()),
                ("ANTHROPIC_API_KEY".into(), "syn-api".into()),
            ])
            .unwrap()
            .as_ref(),
            &["syn-oauth".to_owned(), "syn-api".to_owned()]
        );
        assert!(env_launch_secrets(&[(
            "CLAUDE_CODE_OAUTH_TOKEN".into(),
            "x".repeat(MAX_SECRET_BYTES + 1).into()
        )])
        .is_none());
    }
}
