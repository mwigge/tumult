//! Whether admin of a demo still has the known password, so the sign-in page
//! can say it to a person who opens a new demo.

use std::sync::{Arc, Mutex, PoisonError};

use tumult_auth::SignInRules;

use crate::error::ApiError;
use crate::sql_util::with_reader;
use crate::ApiState;

/// The first user of a server.
const ADMIN: &str = "admin";

/// The password of every person of a new demo, unless its settings name
/// another one.
const KNOWN: &str = "admin";

/// The hash that was last checked against [`KNOWN`], and the outcome. A check
/// takes the time of a sign-in, and `GET /api/me` asks for no credential, so
/// each hash is checked once.
#[derive(Default)]
pub(crate) struct KnownPassword(Mutex<Option<(String, bool)>>);

impl KnownPassword {
    /// Whether `hash` is of [`KNOWN`].
    fn opens(&self, hash: &str) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, known)) = last.as_ref().filter(|(checked, _)| checked == hash) {
            return *known;
        }
        let known = tumult_auth::verify_password(hash, KNOWN);
        *last = Some((hash.to_string(), known));
        known
    }
}

/// Whether admin of this demo signs in with the known password. `None` on
/// every other server, which reads nothing for it.
pub(super) async fn of_the_demo(state: &ApiState) -> Result<Option<bool>, ApiError> {
    if state.sign_in_rules != SignInRules::Demo {
        return Ok(None);
    }
    let known = Arc::clone(&state.known_password);
    with_reader(&state.db_path, move |reader| {
        let admin = reader.user_by_username(ADMIN).map_err(|e| e.to_string())?;
        Ok(admin.is_some_and(|admin| !admin.disabled && known.opens(&admin.password_hash)))
    })
    .await
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_checked_once_and_another_hash_again() {
        let known = KnownPassword::default();
        let admin = tumult_auth::hash_password(KNOWN).unwrap();
        assert!(known.opens(&admin));
        assert_eq!(*known.0.lock().unwrap(), Some((admin.clone(), true)));

        // The kept outcome answers for the same hash: no second check.
        *known.0.lock().unwrap() = Some((admin.clone(), false));
        assert!(!known.opens(&admin));

        let changed = tumult_auth::hash_password("another").unwrap();
        assert!(!known.opens(&changed));
        assert!(known.opens(&admin), "a new hash is checked again");
    }
}
