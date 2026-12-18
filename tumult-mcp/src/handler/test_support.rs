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

/// The tool policy file of the operator of a test server at `root`: an
/// exact entry for each step of the experiments in `root` now, kept in
/// `root/.admin`. `None` when they have no step to allow.
pub(crate) fn operator_policy_of(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let admin = root.join(".admin");
    tumult_test_utils::allow_steps_in_folder(&admin, root);
    let file = admin.join(".tumult").join("tools.toon");
    file.exists().then_some(file)
}
