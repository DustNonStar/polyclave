use axum::{
    extract::{MatchedPath, Path, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    RequestExt,
};
use polyclave_store::{
    stage3::{DeviceAccess, DeviceAuthorization},
    Store,
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct AuthenticatedDeviceId(pub DeviceAuthorization);

impl AuthenticatedDeviceId {
    pub fn can_manage_ticket(&self) -> bool {
        matches!(self.0.access, DeviceAccess::Owner | DeviceAccess::LocalCli)
    }

    async fn permits(&self, request: &mut Request) -> bool {
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str);
        let operation = (request.method(), route);
        match &self.0.access {
            DeviceAccess::Owner => true,
            // Scope restricted readers by the router's matched operation and
            // decoded Hub ID. Global feeds and all unlisted routes are closed.
            DeviceAccess::ReadOnly { project_ids } => match operation {
                (&Method::GET, Some("/api/sessions")) => true, // filtered by sessions()
                (&Method::GET, Some("/api/sessions/{id}/messages"))
                | (&Method::POST, Some("/api/sessions/{id}/repo-file")) => request
                    .extract_parts::<Path<String>>()
                    .await
                    .is_ok_and(|Path(id)| project_ids.contains(&id)),
                _ => false,
            },
            DeviceAccess::Legacy | DeviceAccess::LocalCli => match operation {
                (&Method::POST, Some("/api/pairing/tickets" | "/api/devices/{id}/revoke")) => false,
                (&Method::POST, Some("/api/sessions")) => self.0.access == DeviceAccess::LocalCli,
                _ => true,
            },
        }
    }
}

/// A proxy identity is binding evidence, never a device or a grant on its own.
/// Reject malformed/ambiguous headers instead of treating them as loopback.
pub(crate) fn peer_identity(headers: &axum::http::HeaderMap) -> Result<Option<&str>, StatusCode> {
    let mut values = headers.get_all("tailscale-user-login").iter();
    match (values.next(), values.next()) {
        (None, None) => Ok(None),
        (Some(value), None) => value
            .to_str()
            .ok()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Some)
            .ok_or(StatusCode::FORBIDDEN),
        _ => Err(StatusCode::FORBIDDEN),
    }
}

#[derive(Clone)]
pub struct LocalAuth {
    token: Arc<str>,
    host: String,
    web_origin: String,
    store: Option<Store>,
}

impl LocalAuth {
    #[cfg(test)]
    pub fn new(token: String, port: u16) -> Self {
        Self::with_store(token, port, None)
    }

    pub fn with_store(token: String, port: u16, store: Option<Store>) -> Self {
        Self {
            token: token.into(),
            host: format!("127.0.0.1:{port}"),
            web_origin: format!("http://127.0.0.1:{port}"),
            store,
        }
    }
    /// Whether a browser may call the daemon with this `Origin`.
    ///
    /// The desktop page and the Tauri shell are accepted by name. A phone or
    /// tablet reaches the daemon through Tailscale Serve, which terminates TLS
    /// and sets the identity header; then that page's own origin is accepted too,
    /// but only when the origin is `https` and names exactly the `Host` the
    /// browser used, so a cross-site page is still refused.
    pub fn origin_allowed(&self, origin: &str, host: Option<&str>, peer: Option<&str>) -> bool {
        if origin == self.web_origin
            || matches!(
                origin,
                "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
            )
        {
            return true;
        }
        match (peer, host) {
            (Some(peer), Some(host)) => !peer.is_empty() && same_https_origin(origin, host),
            _ => false,
        }
    }
    /// The loopback `Host` value the desktop page uses.
    pub fn loopback_host(&self) -> &str {
        &self.host
    }
    fn matches(&self, secret: &[u8]) -> bool {
        let expected = self.token.as_bytes();
        secret.len() == expected.len()
            && secret
                .iter()
                .zip(expected)
                .fold(0, |acc, (&a, &b)| acc | (a ^ b))
                == 0
    }
}

pub async fn require(State(auth): State<LocalAuth>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    // Only the identity Tailscale Serve sets. A Mesh node header is a routing
    // label a caller can write itself, so it is never an identity.
    let peer_identity = match peer_identity(headers) {
        Ok(peer) => peer,
        Err(status) => return status.into_response(),
    };
    // Exactly one Host header, or none is trusted: a duplicated or missing Host
    // cannot prove which origin the browser reached.
    let host = if headers.get_all(header::HOST).iter().count() == 1 {
        headers.get(header::HOST).and_then(|v| v.to_str().ok())
    } else {
        None
    };
    let loopback_host = host == Some(auth.host.as_str());
    if !loopback_host && (peer_identity.is_none() || auth.store.is_none()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let origin = match headers.get(header::ORIGIN) {
        Some(v)
            if headers.get_all(header::ORIGIN).iter().count() == 1
                && v.to_str()
                    .is_ok_and(|s| auth.origin_allowed(s, host, peer_identity)) =>
        {
            Some(v.clone())
        }
        Some(_) => return StatusCode::FORBIDDEN.into_response(),
        None => None,
    };
    let preflight = request.method() == Method::OPTIONS
        && origin.is_some()
        && headers
            .get("access-control-request-method")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|m| matches!(m, "GET" | "POST" | "PUT" | "DELETE"));
    if !preflight {
        let key = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "));
        let single_auth = headers.get_all(header::AUTHORIZATION).iter().count() == 1;
        let key = key.filter(|_| single_auth);
        let owner = peer_identity.is_none() && key.is_some_and(|k| auth.matches(k));
        if !owner {
            let verified = match (auth.store, key.and_then(|k| std::str::from_utf8(k).ok())) {
                (Some(store), Some(token)) => {
                    let token = token.to_owned();
                    let peer = peer_identity.map(str::to_owned);
                    tokio::task::spawn_blocking(move || {
                        store.authenticate_device(&token, peer.as_deref())
                    })
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .flatten()
                }
                _ => None,
            };
            let Some(verified) = verified else {
                let mut r = StatusCode::UNAUTHORIZED.into_response();
                cors(&mut r, origin);
                return r;
            };
            let device = AuthenticatedDeviceId(verified);
            if !device.permits(&mut request).await {
                let mut r = StatusCode::FORBIDDEN.into_response();
                cors(&mut r, origin);
                return r;
            }
            request.extensions_mut().insert(device);
        }
    }
    let mut response = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    };
    cors(&mut response, origin);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// QR links and allowed remote page origins must agree. HTTP's structured URI
/// parser permits arbitrary reg-names and an unparsable port looks like no port;
/// require a DNS name or IP literal and validate any explicit port separately.
pub(crate) fn pairing_authority(value: &str) -> Option<axum::http::uri::Authority> {
    let uri = value.parse::<axum::http::Uri>().ok()?;
    if uri.scheme() != Some(&axum::http::uri::Scheme::HTTPS)
        || uri.path() != "/"
        || uri.query().is_some()
        || value.contains(['#', '@', '\\'])
    {
        return None;
    }
    let authority = uri.into_parts().authority?;
    let host = authority.host();
    if let Some(literal) = host.strip_prefix('[') {
        literal
            .strip_suffix(']')?
            .parse::<std::net::Ipv6Addr>()
            .ok()?;
    } else if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        host.parse::<std::net::Ipv4Addr>().ok()?;
    } else {
        let name = host.strip_suffix('.').unwrap_or(host);
        if name.len() > 253
            || !name.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
    }
    let suffix = authority.as_str().strip_prefix(host)?;
    if !suffix.is_empty() {
        let digits = suffix.strip_prefix(':')?;
        if !digits.bytes().all(|b| b.is_ascii_digit()) || authority.port_u16()? == 0 {
            return None;
        }
    }
    Some(authority)
}

fn same_https_origin(origin: &str, host: &str) -> bool {
    !origin.ends_with('/')
        && pairing_authority(origin).is_some_and(|a| a.as_str().eq_ignore_ascii_case(host))
}

fn cors(response: &mut Response, origin: Option<HeaderValue>) {
    if let Some(origin) = origin {
        let headers = response.headers_mut();
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, DELETE"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type, Last-Event-ID"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, middleware, routing::any, Router};
    use tower::ServiceExt;

    fn test_app() -> Router {
        Router::new()
            .route(
                "/api/settings/hidden-projects",
                any(|| async { StatusCode::OK }),
            )
            .layer(middleware::from_fn_with_state(
                LocalAuth::new("test-only".into(), 4310),
                require,
            ))
    }

    #[tokio::test]
    async fn preflight_allows_put_for_a_desktop_origin() {
        let app = test_app();

        let put_preflight = Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/settings/hidden-projects")
            .header(header::HOST, "127.0.0.1:4310")
            .header(header::ORIGIN, "tauri://localhost")
            .header("access-control-request-method", "PUT")
            .header(
                "access-control-request-headers",
                "authorization, content-type",
            )
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(put_preflight).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("tauri://localhost")
        );
        let allow_methods = response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_METHODS)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            allow_methods.split(',').any(|m| m.trim() == "PUT"),
            "expected PUT in access-control-allow-methods, got {allow_methods:?}"
        );

        let patch_preflight = Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/settings/hidden-projects")
            .header(header::HOST, "127.0.0.1:4310")
            .header(header::ORIGIN, "tauri://localhost")
            .header("access-control-request-method", "PATCH")
            .header(
                "access-control-request-headers",
                "authorization, content-type",
            )
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(patch_preflight).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let allow_methods = response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_METHODS)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !allow_methods.split(',').any(|m| m.trim() == "PATCH"),
            "unexpected PATCH in access-control-allow-methods: {allow_methods:?}"
        );
    }
}
