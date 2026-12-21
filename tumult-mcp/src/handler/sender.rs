//! What the transport says about the sender of a request.

use std::collections::HashMap;

use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use rmcp::model::{ProtocolVersion, RequestMetaObject};
use rmcp::service::RequestContext;
use rmcp::RoleServer;

use super::caller::Caller;

/// The header that names the session of a request over HTTP.
const SESSION_ID: &str = "mcp-session-id";

/// Why a header gives no token. The text goes out with the 401.
const MISSING_TOKEN: &str = "Missing access token in Authorization header";
const NOT_BEARER: &str = "Invalid Authorization header format, expected 'Bearer TOKEN'";

/// What the transport says about the sender of one request.
///
/// It is read from the request itself and lives as long as the request does.
/// More than one caller can send on a session, so nothing about a caller is
/// kept on the session.
#[derive(Default)]
pub(crate) struct Sender {
    /// `Bearer <token>`, from the `Authorization` header.
    pub(super) authorization: Option<String>,
    /// The id of the session the request belongs to.
    pub(super) session: Option<String>,
    /// The trace the sender is in, as W3C `traceparent` and `tracestate`.
    /// Empty when it names none.
    pub(super) trace: HashMap<String, String>,
    /// Over HTTP, who the transport found the caller to be. `None` over
    /// stdio, where the handler asks the auth config.
    pub(super) caller: Option<Caller>,
    /// The name the client gave itself when it opened the session: text
    /// of the client, not checked.
    pub(super) client: Option<String>,
}

impl Sender {
    pub(super) fn of(context: &RequestContext<RoleServer>) -> Self {
        // A request over stdio has no headers.
        let none = HeaderMap::new();
        let parts = context.extensions.get::<Parts>();
        let headers = parts.map_or(&none, |parts| &parts.headers);
        Self {
            // The transport has refused a request without a token already,
            // where tokens are configured.
            authorization: bearer_token(headers)
                .ok()
                .map(|token| format!("Bearer {token}")),
            session: session_id(context.protocol_version().as_ref(), headers),
            trace: trace(&context.meta, headers),
            caller: parts.and_then(|parts| parts.extensions.get::<Caller>().cloned()),
            client: context
                .peer
                .peer_info()
                .map(|info| info.client_info.name.clone()),
        }
    }
}

/// The session of a request, when its revision has sessions. The transport
/// has checked that such a session is there. From 2026-07-28 on there are
/// none, and the header is only text a client has sent.
fn session_id(revision: Option<&ProtocolVersion>, headers: &HeaderMap) -> Option<String> {
    if revision.is_some_and(|revision| *revision >= ProtocolVersion::V_2026_07_28) {
        return None;
    }
    let id = headers.get(SESSION_ID)?.to_str().ok()?;
    Some(id.to_owned())
}

/// The trace in the `_meta` of a request, else the one in the headers of the
/// HTTP request that carries it.
fn trace(meta: &RequestMetaObject, headers: &HeaderMap) -> HashMap<String, String> {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let (parent, state) = match meta.get_traceparent() {
        Some(parent) => (Some(parent), meta.get_tracestate()),
        None => (header("traceparent"), header("tracestate")),
    };
    [("traceparent", parent), ("tracestate", state)]
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
        .collect()
}

/// The token of an `Authorization: Bearer <token>` header, or the reason
/// there is none.
pub(crate) fn bearer_token(headers: &HeaderMap) -> Result<String, &'static str> {
    let value = headers.get(AUTHORIZATION).ok_or(MISSING_TOKEN)?;
    let value = String::from_utf8_lossy(value.as_bytes());
    match value.trim().split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => {
            Ok(token.trim().to_owned())
        }
        _ => Err(NOT_BEARER),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(session: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(SESSION_ID, session.parse().unwrap());
        headers
    }

    #[test]
    fn a_session_id_counts_only_in_a_revision_with_sessions() {
        let headers = headers("s-1");
        for revision in [None, Some(ProtocolVersion::V_2025_11_25)] {
            assert_eq!(
                session_id(revision.as_ref(), &headers).as_deref(),
                Some("s-1"),
                "{revision:?}"
            );
        }
        assert_eq!(
            session_id(Some(&ProtocolVersion::V_2026_07_28), &headers),
            None
        );
    }

    #[test]
    fn the_state_of_a_trace_comes_from_where_its_parent_does() {
        let mut headers = HeaderMap::new();
        headers.insert("traceparent", "of-the-header".parse().unwrap());
        headers.insert("tracestate", "state=header".parse().unwrap());
        let mut meta = RequestMetaObject::default();
        let named = |meta: &RequestMetaObject| {
            let trace = trace(meta, &headers);
            ["traceparent", "tracestate"].map(|name| trace.get(name).cloned())
        };

        let header = ["of-the-header", "state=header"].map(|value| Some(value.to_string()));
        assert_eq!(named(&meta), header);
        meta.set_traceparent("of-the-call");
        assert_eq!(named(&meta), [Some("of-the-call".into()), None]);
        meta.set_tracestate("state=call");
        let call = ["of-the-call", "state=call"].map(|value| Some(value.to_string()));
        assert_eq!(named(&meta), call);
        assert!(super::trace(&RequestMetaObject::default(), &HeaderMap::new()).is_empty());
    }
}
