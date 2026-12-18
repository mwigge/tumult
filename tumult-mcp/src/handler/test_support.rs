//! Shared test doubles for handler round-trip tests.

use rmcp::model::RequestMetaObject;

use super::sender::Sender;

/// The sender of a request without headers: the stdio case.
pub(crate) fn stub_runtime() -> Sender {
    Sender::default()
}

/// The sender of a request over HTTP with `Authorization: Bearer <token>`.
pub(crate) fn stub_runtime_with_bearer(token: &str) -> Sender {
    Sender {
        authorization: Some(format!("Bearer {token}")),
        ..Sender::default()
    }
}

/// The `_meta` of a request that gives its authorization there.
pub(crate) fn meta_with_authorization(authorization: &str) -> RequestMetaObject {
    let mut meta = RequestMetaObject::default();
    meta.0.insert("authorization".into(), authorization.into());
    meta
}
