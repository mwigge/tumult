//! The environment a request asks for, and whether it named one.

use serde::Deserialize;

/// The environment of a request: `dev` when the caller named none, as older
/// clients do. The default is kept apart from what a caller wrote, so that
/// it never passes as what a person said.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub(crate) struct AskedEnv {
    pub(crate) name: String,
    pub(crate) stated: bool,
}

impl From<String> for AskedEnv {
    fn from(name: String) -> Self {
        Self { name, stated: true }
    }
}

impl Default for AskedEnv {
    fn default() -> Self {
        Self {
            name: "dev".into(),
            stated: false,
        }
    }
}

impl std::ops::Deref for AskedEnv {
    type Target = str;

    fn deref(&self) -> &str {
        &self.name
    }
}
