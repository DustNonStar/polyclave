use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

pub(crate) const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn daemon_request(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    daemon_request_with_timeout(port, state_dir, method, path, body, DEFAULT_HTTP_TIMEOUT)
}

pub(crate) fn daemon_request_with_timeout(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Value, String> {
    let auth_path = crate::local_auth_path(state_dir);
    let raw_cred = std::fs::read_to_string(&auth_path).map_err(|err| {
        format!("Could not read daemon auth file ({err}). Make sure polyclaved is running.")
    })?;
    let cred = raw_cred.trim();
    if cred.is_empty() {
        return Err("Daemon auth file is empty. Restart polyclaved.".to_owned());
    }
    let timeout = timeout.max(Duration::from_millis(50));
    let (status, raw_body) = http_json_call(port, method, path, cred, body, timeout)
        .map_err(|err| scrub_text(&err, cred))?;
    let clean_body = scrub_text(&raw_body, cred);
    if !(200..300).contains(&status) {
        let scrubbed_err = match serde_json::from_str::<Value>(&clean_body) {
            Ok(mut v) => {
                scrub_json_value(&mut v, cred);
                v.to_string()
            }
            Err(_) => clean_body.trim().to_owned(),
        };
        return Err(format!("HTTP {status}: {scrubbed_err}"));
    }
    if clean_body.trim().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    let mut parsed: Value = serde_json::from_str(&clean_body)
        .map_err(|err| format!("Invalid JSON response from daemon ({err}): {clean_body}"))?;
    scrub_json_value(&mut parsed, cred);
    Ok(parsed)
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

pub(crate) fn http_json_call(
    port: u16,
    method: &str,
    path: &str,
    cred: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|err| format!("Failed to connect to polyclaved: {err}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let body_bytes = match body {
        Some(v) => serde_json::to_vec(v).map_err(|err| format!("JSON encode error: {err}"))?,
        None => Vec::new(),
    };
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {cred}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .and_then(|()| stream.write_all(&body_bytes))
        .and_then(|()| stream.flush())
        .map_err(|err| format!("Failed to write request to polyclaved: {err}"))?;

    let mut reader = BufReader::new(stream);
    read_http_response(&mut reader)
}

pub(crate) fn read_http_response<R: BufRead>(reader: &mut R) -> Result<(u16, String), String> {
    let mut status_line = String::new();
    let n = read_bounded_line(reader, &mut status_line, MAX_HEADER_BYTES)?;
    if n == 0 {
        return Err("Empty HTTP response from polyclaved".to_owned());
    }
    let status = parse_status_line(&status_line)?;

    let mut header_bytes = n;
    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;

    loop {
        let mut line = String::new();
        let read = read_bounded_line(reader, &mut line, MAX_HEADER_BYTES - header_bytes)?;
        if read == 0 {
            return Err("Malformed HTTP response: unexpected EOF in headers".to_owned());
        }
        header_bytes = header_bytes
            .checked_add(read)
            .ok_or_else(|| "HTTP response headers overflow".to_owned())?;
        if header_bytes > MAX_HEADER_BYTES {
            return Err("HTTP response headers exceed limit".to_owned());
        }
        if line == "\r\n" {
            break;
        }
        let trimmed = line
            .strip_suffix("\r\n")
            .ok_or_else(|| "Malformed HTTP header line ending".to_owned())?;
        let (name, value) = trimmed
            .split_once(':')
            .ok_or_else(|| format!("Malformed HTTP header: {trimmed}"))?;
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            return Err("Empty HTTP header name".to_owned());
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            if value.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
        } else if name.eq_ignore_ascii_case("content-length") {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| format!("Invalid Content-Length header: {value}"))?;
            if parsed > MAX_RESPONSE_BYTES {
                return Err("HTTP response body exceeds size limit".to_owned());
            }
            if let Some(prev) = content_length {
                if prev != parsed {
                    return Err("Conflicting Content-Length headers".to_owned());
                }
            } else {
                content_length = Some(parsed);
            }
        }
    }

    if is_chunked && content_length.is_some() {
        return Err("Invalid HTTP response: both Content-Length and chunked encoding".to_owned());
    }

    let body_bytes = if is_chunked {
        read_chunked_body(reader)?
    } else if let Some(len) = content_length {
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|err| format!("Truncated HTTP response body: {err}"))?;
        buf
    } else {
        let mut buf = Vec::new();
        let mut limited = reader.take((MAX_RESPONSE_BYTES as u64) + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|err| format!("Failed to read HTTP response body: {err}"))?;
        if buf.len() > MAX_RESPONSE_BYTES {
            return Err("HTTP response body exceeds size limit".to_owned());
        }
        buf
    };

    let body = String::from_utf8(body_bytes)
        .map_err(|_| "Non-UTF-8 HTTP response body from polyclaved".to_owned())?;
    Ok((status, body))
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
) -> Result<usize, String> {
    let mut total = 0usize;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|err| format!("Failed to read from polyclaved: {err}"))?;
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
            .ok_or_else(|| "HTTP line length overflow".to_owned())?;
        if next_total > limit {
            return Err("HTTP line exceeds maximum allowed length".to_owned());
        }
        let chunk = std::str::from_utf8(&available[..take])
            .map_err(|_| "Non-UTF-8 HTTP header bytes".to_owned())?;
        out.push_str(chunk);
        reader.consume(take);
        total = next_total;
        if newline_pos.is_some() {
            return Ok(total);
        }
    }
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        let n = read_bounded_line(reader, &mut size_line, 4096)?;
        if n == 0 {
            return Err("Truncated chunked HTTP body: missing chunk size".to_owned());
        }
        let trimmed = size_line
            .strip_suffix("\r\n")
            .ok_or_else(|| "Malformed chunk size line ending".to_owned())?;
        let size_hex = trimmed.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty() {
            return Err("Empty chunk size".to_owned());
        }
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("Invalid chunk size: {size_hex}"))?;
        if size == 0 {
            // Consume optional trailer headers until the terminating empty CRLF line.
            loop {
                let mut trailer = String::new();
                let tn = read_bounded_line(reader, &mut trailer, 4096)?;
                if tn == 0 {
                    return Err("Truncated chunked HTTP body: missing terminating CRLF".to_owned());
                }
                if !trailer.ends_with("\r\n") {
                    return Err("Malformed chunk trailer line ending".to_owned());
                }
                if trailer == "\r\n" {
                    break;
                }
            }
            break;
        }
        let new_len = out
            .len()
            .checked_add(size)
            .ok_or_else(|| "Chunked HTTP body size overflow".to_owned())?;
        if new_len > MAX_RESPONSE_BYTES {
            return Err("Chunked HTTP body exceeds size limit".to_owned());
        }
        let start = out.len();
        out.resize(new_len, 0);
        reader
            .read_exact(&mut out[start..new_len])
            .map_err(|err| format!("Truncated chunked HTTP body: {err}"))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|err| format!("Truncated chunk delimiter: {err}"))?;
        if &crlf != b"\r\n" {
            return Err("Malformed chunk data terminator (expected CRLF)".to_owned());
        }
    }
    Ok(out)
}
