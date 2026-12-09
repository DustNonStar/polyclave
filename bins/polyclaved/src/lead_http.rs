use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_POLL_SLICE: Duration = Duration::from_millis(50);
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_TRAILER_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
static AUTOSTART: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_autostart(enabled: bool) {
    AUTOSTART.store(enabled, Ordering::SeqCst);
}

fn should_autostart(result: &Result<Value, DaemonError>, missing_token: bool) -> bool {
    matches!(result, Err(DaemonError::Other(message)) if
        message.starts_with("Failed to connect to polyclaved:")
        || (missing_token && message.starts_with("Could not read daemon auth file (")))
}

#[cfg(test)]
mod autostart_tests {
    use super::*;

    #[test]
    fn startup_only_for_missing_token_or_failed_connection() {
        let missing = Err(DaemonError::Other(
            "Could not read daemon auth file (missing)".into(),
        ));
        let connection = Err(DaemonError::Other(
            "Failed to connect to polyclaved: refused".into(),
        ));
        assert!(should_autostart(&missing, true));
        assert!(!should_autostart(&missing, false));
        assert!(should_autostart(&connection, false));
        for message in [
            "HTTP 401: denied",
            "HTTP 500: error",
            "Daemon auth file is empty",
        ] {
            assert!(!should_autostart(
                &Err(DaemonError::Other(message.into())),
                true
            ));
        }
        assert!(!should_autostart(&Err(DaemonError::Cancelled), true));
    }
}

#[derive(Debug)]
pub(crate) enum DaemonError {
    TimedOut(String),
    Cancelled,
    Other(String),
}

impl DaemonError {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::TimedOut(msg) | Self::Other(msg) => msg,
            Self::Cancelled => "request cancelled".to_owned(),
        }
    }
}

#[cfg(test)]
static ON_BODY_READ: std::sync::Mutex<Option<std::sync::mpsc::Sender<String>>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
pub(crate) fn set_on_body_read_hook(tx: Option<std::sync::mpsc::Sender<String>>) {
    *ON_BODY_READ.lock().unwrap_or_else(|e| e.into_inner()) = tx;
}

#[cfg(test)]
fn notify_body_read_entered(path: &str) {
    if let Some(tx) = ON_BODY_READ
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let _ = tx.send(path.to_owned());
    }
}

pub(crate) fn daemon_request_with_cancel(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
    cancel: Option<&AtomicBool>,
) -> Result<Value, String> {
    daemon_request_with_deadline(
        port,
        state_dir,
        method,
        path,
        body,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        cancel,
    )
    .map_err(DaemonError::into_message)
}

pub(crate) fn daemon_request_with_deadline(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<Value, DaemonError> {
    let result = daemon_request_once(port, state_dir, method, path, body, deadline, cancel);
    let missing_token = std::env::var("POLYCLAVE_TOKEN")
        .ok()
        .is_none_or(|value| value.trim().is_empty())
        && matches!(std::fs::metadata(crate::local_auth_path(state_dir)), Err(ref e) if e.kind() == io::ErrorKind::NotFound);
    if AUTOSTART.load(Ordering::SeqCst) && should_autostart(&result, missing_token) {
        crate::daemon::start_on_demand(state_dir, port, deadline, cancel)?;
        return daemon_request_once(port, state_dir, method, path, body, deadline, cancel);
    }
    result
}

fn daemon_request_once(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<Value, DaemonError> {
    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
        return Err(DaemonError::Cancelled);
    }
    let cred = resolve_credential(state_dir, std::env::var("POLYCLAVE_TOKEN").ok().as_deref())?;
    let (status, raw_body) = http_json_call(port, method, path, &cred, body, deadline, cancel)
        .map_err(|err| match err {
            DaemonError::TimedOut(msg) => DaemonError::TimedOut(scrub_text(&msg, &cred)),
            DaemonError::Cancelled => DaemonError::Cancelled,
            DaemonError::Other(msg) => DaemonError::Other(scrub_text(&msg, &cred)),
        })?;
    let clean_body = scrub_text(&raw_body, &cred);
    if !(200..300).contains(&status) {
        let scrubbed_err = match serde_json::from_str::<Value>(&clean_body) {
            Ok(mut v) => {
                scrub_json_value(&mut v, &cred);
                v.to_string()
            }
            Err(_) => clean_body.trim().to_owned(),
        };
        return Err(DaemonError::Other(format!("HTTP {status}: {scrubbed_err}")));
    }
    if clean_body.trim().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    let mut parsed: Value = serde_json::from_str(&clean_body).map_err(|err| {
        DaemonError::Other(format!(
            "Invalid JSON response from daemon ({err}): {clean_body}"
        ))
    })?;
    scrub_json_value(&mut parsed, &cred);
    Ok(parsed)
}

pub(crate) fn resolve_credential(
    state_dir: &Path,
    env_token: Option<&str>,
) -> Result<String, DaemonError> {
    let raw_cred = match env_token.filter(|s| !s.trim().is_empty()) {
        Some(token) => token.to_owned(),
        None => std::fs::read_to_string(crate::local_auth_path(state_dir)).map_err(|err| {
            DaemonError::Other(format!(
                "Could not read daemon auth file ({err}). Make sure polyclaved is running."
            ))
        })?,
    };
    let cred = raw_cred.trim();
    if cred.is_empty() {
        return Err(DaemonError::Other(
            "Daemon auth file is empty. Restart polyclaved.".to_owned(),
        ));
    }
    Ok(cred.to_owned())
}

pub(crate) fn scrub_text(text: &str, cred: &str) -> String {
    if cred.is_empty() {
        return text.to_owned();
    }
    text.replace(cred, "[REDACTED]")
}

pub(crate) fn scrub_json_value(value: &mut Value, cred: &str) {
    if cred.is_empty() {
        return;
    }
    match value {
        Value::String(s) => {
            if s.contains(cred) {
                *s = s.replace(cred, "[REDACTED]");
            }
        }
        Value::Array(items) => {
            for item in items {
                scrub_json_value(item, cred);
            }
        }
        Value::Object(map) => {
            let entries: Vec<(String, Value)> = std::mem::take(map).into_iter().collect();
            for (k, mut v) in entries {
                let clean_key = scrub_text(&k, cred);
                scrub_json_value(&mut v, cred);
                map.insert(clean_key, v);
            }
        }
        _ => {}
    }
}

struct DeadlineStream<'a> {
    stream: TcpStream,
    deadline: Instant,
    cancel: Option<&'a AtomicBool>,
}

impl<'a> DeadlineStream<'a> {
    fn is_cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::SeqCst))
    }

    fn next_slice(&self) -> io::Result<Duration> {
        if self.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "request cancelled",
            ));
        }
        let rem = self.deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "HTTP request deadline exceeded",
            ));
        }
        if self.cancel.is_some() {
            Ok(rem.min(CANCEL_POLL_SLICE))
        } else {
            Ok(rem)
        }
    }
}

impl Read for DeadlineStream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let slice = self.next_slice()?;
            self.stream.set_read_timeout(Some(slice))?;
            match self.stream.read(buf) {
                Ok(n) => return Ok(n),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    if self.is_cancelled() {
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionAborted,
                            "request cancelled",
                        ));
                    }
                    if Instant::now() >= self.deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "HTTP request deadline exceeded",
                        ));
                    }
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl Write for DeadlineStream<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let slice = self.next_slice()?;
            self.stream.set_write_timeout(Some(slice))?;
            match self.stream.write(buf) {
                Ok(n) => return Ok(n),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    if self.is_cancelled() {
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionAborted,
                            "request cancelled",
                        ));
                    }
                    if Instant::now() >= self.deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "HTTP request deadline exceeded",
                        ));
                    }
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let slice = self.next_slice()?;
        self.stream.set_write_timeout(Some(slice))?;
        self.stream.flush()
    }
}

fn map_io_err(context: &str, err: io::Error) -> DaemonError {
    if err.kind() == io::ErrorKind::ConnectionAborted && err.to_string().contains("cancelled") {
        DaemonError::Cancelled
    } else if matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        DaemonError::TimedOut(format!("{context}: {err}"))
    } else {
        DaemonError::Other(format!("{context}: {err}"))
    }
}

pub(crate) fn http_json_call(
    port: u16,
    method: &str,
    path: &str,
    cred: &str,
    body: Option<&Value>,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<(u16, String), DaemonError> {
    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
        return Err(DaemonError::Cancelled);
    }
    let connect_timeout = deadline.saturating_duration_since(Instant::now());
    if connect_timeout.is_zero() {
        return Err(DaemonError::TimedOut(
            "HTTP request deadline exceeded before connect".to_owned(),
        ));
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|err| map_io_err("Failed to connect to polyclaved", err))?;
    let mut ds = DeadlineStream {
        stream,
        deadline,
        cancel,
    };

    let body_bytes = match body {
        Some(v) => serde_json::to_vec(v)
            .map_err(|err| DaemonError::Other(format!("JSON encode error: {err}")))?,
        None => Vec::new(),
    };
    let host_ip = Ipv4Addr::LOCALHOST;
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_ip}:{port}\r\nAuthorization: Bearer {cred}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    ds.write_all(req.as_bytes())
        .and_then(|()| ds.write_all(&body_bytes))
        .and_then(|()| ds.flush())
        .map_err(|err| map_io_err("Failed to write request to polyclaved", err))?;

    let mut reader = BufReader::new(ds);
    read_http_response_for_path(&mut reader, path)
}

#[cfg(test)]
pub(crate) fn read_http_response<R: BufRead>(reader: &mut R) -> Result<(u16, String), DaemonError> {
    read_http_response_for_path(reader, "")
}

fn read_http_response_for_path<R: BufRead>(
    reader: &mut R,
    #[allow(unused_variables)] path: &str,
) -> Result<(u16, String), DaemonError> {
    let mut status_line = String::new();
    let n = read_bounded_line(reader, &mut status_line, MAX_HEADER_BYTES)?;
    if n == 0 {
        return Err(DaemonError::Other(
            "Empty HTTP response from polyclaved".to_owned(),
        ));
    }
    let status = parse_status_line(&status_line).map_err(DaemonError::Other)?;

    let mut header_bytes = n;
    let mut content_length: Option<usize> = None;
    let mut transfer_codings: Vec<String> = Vec::new();

    loop {
        let mut line = String::new();
        let read = read_bounded_line(reader, &mut line, MAX_HEADER_BYTES - header_bytes)?;
        if read == 0 {
            return Err(DaemonError::Other(
                "Malformed HTTP response: unexpected EOF in headers".to_owned(),
            ));
        }
        header_bytes = header_bytes
            .checked_add(read)
            .ok_or_else(|| DaemonError::Other("HTTP response headers overflow".to_owned()))?;
        if header_bytes > MAX_HEADER_BYTES {
            return Err(DaemonError::Other(
                "HTTP response headers exceed limit".to_owned(),
            ));
        }
        if line == "\r\n" {
            break;
        }
        let (name, value) = parse_header_line(&line).map_err(DaemonError::Other)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            let mut saw_any = false;
            for part in value.split(',') {
                let coding = part.trim().to_ascii_lowercase();
                if coding.is_empty() {
                    return Err(DaemonError::Other(format!(
                        "Malformed Transfer-Encoding header: {value}"
                    )));
                }
                saw_any = true;
                transfer_codings.push(coding);
            }
            if !saw_any {
                return Err(DaemonError::Other(
                    "Empty Transfer-Encoding header".to_owned(),
                ));
            }
        } else if name.eq_ignore_ascii_case("content-length") {
            let parsed = value.parse::<usize>().map_err(|_| {
                DaemonError::Other(format!("Invalid Content-Length header: {value}"))
            })?;
            if parsed > MAX_RESPONSE_BYTES {
                return Err(DaemonError::Other(
                    "HTTP response body exceeds size limit".to_owned(),
                ));
            }
            if let Some(prev) = content_length {
                if prev != parsed {
                    return Err(DaemonError::Other(
                        "Conflicting Content-Length headers".to_owned(),
                    ));
                }
            } else {
                content_length = Some(parsed);
            }
        }
    }

    let is_chunked = match transfer_codings.as_slice() {
        [] => false,
        [only] if only == "chunked" => true,
        _ => {
            return Err(DaemonError::Other(format!(
                "Unsupported or invalid Transfer-Encoding: {}",
                transfer_codings.join(", ")
            )));
        }
    };

    if is_chunked && content_length.is_some() {
        return Err(DaemonError::Other(
            "Invalid HTTP response: both Content-Length and chunked encoding".to_owned(),
        ));
    }

    #[cfg(test)]
    notify_body_read_entered(path);

    let body_bytes = if is_chunked {
        read_chunked_body(reader)?
    } else if let Some(len) = content_length {
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|err| map_io_err("Truncated HTTP response body", err))?;
        buf
    } else {
        let mut buf = Vec::new();
        let mut limited = reader.take((MAX_RESPONSE_BYTES as u64) + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|err| map_io_err("Failed to read HTTP response body", err))?;
        if buf.len() > MAX_RESPONSE_BYTES {
            return Err(DaemonError::Other(
                "HTTP response body exceeds size limit".to_owned(),
            ));
        }
        buf
    };

    let body = String::from_utf8(body_bytes).map_err(|_| {
        DaemonError::Other("Non-UTF-8 HTTP response body from polyclaved".to_owned())
    })?;
    Ok((status, body))
}

fn is_http_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn parse_header_line(line: &str) -> Result<(&str, &str), String> {
    let trimmed = line
        .strip_suffix("\r\n")
        .ok_or_else(|| "Malformed HTTP header line ending".to_owned())?;
    let (name, raw_value) = trimmed
        .split_once(':')
        .ok_or_else(|| format!("Malformed HTTP header: {trimmed}"))?;
    if name.is_empty() || !name.bytes().all(is_http_tchar) {
        return Err(format!("Invalid HTTP header name: {name}"));
    }
    let value = raw_value.trim_matches(|c| c == ' ' || c == '\t');
    if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(format!("Invalid control character in HTTP header: {name}"));
    }
    Ok((name, value))
}

fn parse_status_line(line: &str) -> Result<u16, String> {
    let trimmed = line
        .strip_suffix("\r\n")
        .ok_or_else(|| "Malformed HTTP status line ending".to_owned())?;
    let mut parts = trimmed.split_whitespace();
    let version = parts
        .next()
        .ok_or_else(|| "Missing HTTP version".to_owned())?;
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(format!("Unsupported HTTP version: {version}"));
    }
    let code_str = parts
        .next()
        .ok_or_else(|| "Missing HTTP status code".to_owned())?;
    if code_str.len() != 3 || !code_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid HTTP status code: {code_str}"));
    }
    let code = code_str
        .parse::<u16>()
        .map_err(|_| format!("Invalid HTTP status code: {code_str}"))?;
    if !(100..=599).contains(&code) {
        return Err(format!("Out-of-range HTTP status code: {code}"));
    }
    Ok(code)
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    out: &mut String,
    limit: usize,
) -> Result<usize, DaemonError> {
    let mut total = 0usize;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|err| map_io_err("Failed to read from polyclaved", err))?;
        if available.is_empty() {
            return Ok(total);
        }
        let newline_pos = available.iter().position(|&b| b == b'\n');
        let take = match newline_pos {
            Some(pos) => pos + 1,
            None => available.len(),
        };
        let next_total = total
            .checked_add(take)
            .ok_or_else(|| DaemonError::Other("HTTP line length overflow".to_owned()))?;
        if next_total > limit {
            return Err(DaemonError::Other(
                "HTTP line exceeds maximum allowed length".to_owned(),
            ));
        }
        let chunk = std::str::from_utf8(&available[..take])
            .map_err(|_| DaemonError::Other("Non-UTF-8 HTTP header bytes".to_owned()))?;
        out.push_str(chunk);
        reader.consume(take);
        total = next_total;
        if newline_pos.is_some() {
            return Ok(total);
        }
    }
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, DaemonError> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        let n = read_bounded_line(reader, &mut size_line, 4096)?;
        if n == 0 {
            return Err(DaemonError::Other(
                "Truncated chunked HTTP body: missing chunk size".to_owned(),
            ));
        }
        let trimmed = size_line
            .strip_suffix("\r\n")
            .ok_or_else(|| DaemonError::Other("Malformed chunk size line ending".to_owned()))?;
        let size_hex = trimmed.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty() {
            return Err(DaemonError::Other("Empty chunk size".to_owned()));
        }
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| DaemonError::Other(format!("Invalid chunk size: {size_hex}")))?;
        if size == 0 {
            let mut trailer_bytes = 0usize;
            loop {
                let mut trailer = String::new();
                let remaining_limit = MAX_TRAILER_BYTES.saturating_sub(trailer_bytes);
                if remaining_limit == 0 {
                    return Err(DaemonError::Other(
                        "HTTP chunked trailers exceed size limit".to_owned(),
                    ));
                }
                let tn = read_bounded_line(reader, &mut trailer, remaining_limit)?;
                if tn == 0 {
                    return Err(DaemonError::Other(
                        "Truncated chunked HTTP body: missing terminating CRLF".to_owned(),
                    ));
                }
                trailer_bytes = trailer_bytes.checked_add(tn).ok_or_else(|| {
                    DaemonError::Other("HTTP chunked trailer overflow".to_owned())
                })?;
                if trailer == "\r\n" {
                    break;
                }
                parse_header_line(&trailer).map_err(DaemonError::Other)?;
            }
            break;
        }
        let new_len = out
            .len()
            .checked_add(size)
            .ok_or_else(|| DaemonError::Other("Chunked HTTP body size overflow".to_owned()))?;
        if new_len > MAX_RESPONSE_BYTES {
            return Err(DaemonError::Other(
                "Chunked HTTP body exceeds size limit".to_owned(),
            ));
        }
        let start = out.len();
        out.resize(new_len, 0);
        reader
            .read_exact(&mut out[start..new_len])
            .map_err(|err| map_io_err("Truncated chunked HTTP body", err))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|err| map_io_err("Truncated chunk delimiter", err))?;
        if &crlf != b"\r\n" {
            return Err(DaemonError::Other(
                "Malformed chunk data terminator (expected CRLF)".to_owned(),
            ));
        }
    }
    Ok(out)
}
