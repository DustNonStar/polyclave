use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) fn daemon_request(
    port: u16,
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let auth_path = crate::local_auth_path(state_dir);
    let raw_cred = std::fs::read_to_string(&auth_path).map_err(|err| {
        format!("Could not read daemon auth file ({err}). Make sure polyclaved is running.")
    })?;
    let cred = raw_cred.trim();
    if cred.is_empty() {
        return Err("Daemon auth file is empty. Restart polyclaved.".to_owned());
    }
    let (status, raw_body) = http_json_call(port, method, path, cred, body)
        .map_err(|err| err.replace(cred, "[REDACTED]"))?;
    let clean_body = raw_body.replace(cred, "[REDACTED]");
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}: {}", clean_body.trim()));
    }
    if clean_body.trim().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    serde_json::from_str(&clean_body)
        .map_err(|err| format!("Invalid JSON response from daemon ({err}): {clean_body}"))
}

pub(crate) fn http_json_call(
    port: u16,
    method: &str,
    path: &str,
    cred: &str,
    body: Option<&Value>,
) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, HTTP_TIMEOUT)
        .map_err(|err| format!("Failed to connect to polyclaved: {err}"))?;
    let _ = stream.set_read_timeout(Some(HTTP_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_TIMEOUT));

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

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|err| format!("Failed to read response from polyclaved: {err}"))?;
    parse_http_response(&raw)
}

fn parse_http_response(raw: &[u8]) -> Result<(u16, String), String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "Malformed HTTP response from polyclaved".to_owned())?;
    let header_text = std::str::from_utf8(&raw[..sep])
        .map_err(|_| "Non-UTF-8 HTTP response headers".to_owned())?;
    let mut lines = header_text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "Missing HTTP status line".to_owned())?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("Invalid HTTP status line: {status_line}"))?;
    let is_chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });
    let body_slice = &raw[sep + 4..];
    let decoded = if is_chunked {
        decode_chunked_body(body_slice)?
    } else {
        body_slice.to_vec()
    };
    let body = String::from_utf8(decoded)
        .map_err(|_| "Non-UTF-8 HTTP response body from polyclaved".to_owned())?;
    Ok((status, body))
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = data.windows(2).position(|w| w == b"\r\n") else {
            return Err("Malformed chunked HTTP body".to_owned());
        };
        let size_str = std::str::from_utf8(&data[..crlf])
            .map_err(|_| "Invalid chunk size encoding".to_owned())?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_str, 16)
            .map_err(|_| format!("Invalid chunk size: {size_str}"))?;
        data = &data[crlf + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size + 2 {
            return Err("Truncated chunked HTTP body".to_owned());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
    Ok(out)
}
