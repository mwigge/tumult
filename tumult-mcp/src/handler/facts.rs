//! Which facts a caller may read, and the resources that hold them.

use rmcp::model::{ReadResourceResult, RequestMetaObject, ResourceContents};
use rmcp::ErrorData;

use super::{authorization, Caller, Role, Sender, TumultHandler};
use crate::facts::places::{Place, FACT_MIME};
use crate::facts::{self, Answer, Facts, Refused, Source};

/// Why a caller with a token the daemon does not know gets no facts.
const NOT_OF_THE_DAEMON: &str = "the facts come from the daemon, which does not know this token. \
     Use a token for MCP of your own user (POST /api/tokens with \"kind\": \"mcp\")";

impl TumultHandler {
    /// The facts `caller` may read. With a daemon they are asked with the
    /// token of the caller: the bearer of its request over HTTP; over stdio
    /// the token of the person at the terminal. A caller with no token the
    /// daemon knows is refused: the server never asks with a token of its
    /// own for someone else.
    ///
    /// # Errors
    ///
    /// Returns [`Refused`] for such a caller, and when the setting of the
    /// daemon is not one to send a token to.
    pub(super) fn facts_for(
        &self,
        caller: &Caller,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> Result<Facts<'_>, Refused> {
        let daemon = match &self.facts {
            // The lake has every environment. Only a daemon names a user
            // with environments, and then it answers; never here.
            Source::Lake if caller.user().is_some_and(|u| !u.environments.is_empty()) => {
                return Err(Refused::Request(NOT_OF_THE_DAEMON.to_string()))
            }
            Source::Lake => return Ok(Facts::Lake(caller.role().unwrap_or(Role::Admin))),
            Source::NotADaemon(reason) => return Err(Refused::Source(reason.clone())),
            Source::Daemon(daemon) => daemon,
        };
        let token = match caller {
            // The header is what the gate checked. A `_meta` beside it was
            // not, and may name another user.
            Caller::User(_) => token_in(sender.authorization.as_deref()),
            Caller::Open if sender.caller.is_none() => {
                token_in(authorization(meta, sender)).or_else(|| daemon.terminal_token.clone())
            }
            Caller::Open | Caller::Terminal(_) | Caller::Shared(_) => {
                return Err(Refused::Request(NOT_OF_THE_DAEMON.to_string()))
            }
        };
        Ok(Facts::Daemon(daemon, token))
    }

    /// The fact at `place`, as a resource for `caller`.
    ///
    /// # Errors
    ///
    /// Returns a protocol error when the caller gets no such fact.
    pub(super) async fn read_fact(
        &self,
        place: &Place,
        caller: &Caller,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> Result<ReadResourceResult, ErrorData> {
        let _permit = self
            .semaphore
            .acquire()
            .await
            .map_err(|_| ErrorData::internal_error("semaphore closed", None))?;
        let answer = answer_at(place, self.facts_for(caller, meta, sender))
            .await
            .map_err(|refused| match refused {
                Refused::Request(reason) => ErrorData::invalid_params(reason, None),
                Refused::Source(reason) => ErrorData::internal_error(reason, None),
            })?;
        let contents =
            ResourceContents::text(answer.into_text(), place.uri()).with_mime_type(FACT_MIME);
        Ok(ReadResourceResult::new(vec![contents]))
    }
}

/// The token of the daemon in an `Authorization` value.
fn token_in(authorization: Option<&str>) -> Option<String> {
    authorization?
        .strip_prefix("Bearer ")
        .filter(|token| token.starts_with("kro_"))
        .map(str::to_owned)
}

/// The fact at `place`. The catalog and the policy are those of this server:
/// a caller who gets no other facts may still read them.
async fn answer_at(place: &Place, allowed: Result<Facts<'_>, Refused>) -> Result<Answer, Refused> {
    match place {
        Place::FaultCatalog => facts::fault_catalog(),
        Place::Faults(plugin) => facts::faults_of(plugin),
        Place::ToolPolicy => facts::tool_policy(),
        Place::DrDue => facts::dr_due(&allowed?).await,
        Place::GameDayBoard => facts::gameday_board(&allowed?).await,
        Place::GameDayScoreboard(id) => facts::gameday_scoreboard(&allowed?, id).await,
        Place::Risk(id) => facts::risk(&allowed?, id).await,
        Place::Run(id) => facts::run_findings(&allowed?, id).await,
        Place::StarNode(id) => facts::star_node(&allowed?, id).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::{McpAuth, User};
    use tumult_test_utils::EnvGuard;

    const OWN: &str = "kro_of_the_person_at_the_terminal";

    /// A server on a terminal beside a daemon, with the token of its person.
    fn beside_a_daemon() -> TumultHandler {
        let mut env = EnvGuard::lock();
        env.set("TUMULT_DAEMON_URL", "http://127.0.0.1:1")
            .set("TUMULT_DAEMON_TOKEN", OWN);
        let mut handler = TumultHandler::with_auth(std::env::temp_dir(), McpAuth::none());
        handler.facts = Source::from_env(true);
        handler
    }

    /// The token the daemon is asked with for `caller`, who sent `header`.
    /// `over_http` is whether the transport found out who the caller is.
    fn asked_with(caller: &Caller, over_http: bool, header: Option<&str>) -> Option<String> {
        let sender = Sender {
            authorization: header.map(|token| format!("Bearer {token}")),
            caller: over_http.then(|| caller.clone()),
            ..Sender::default()
        };
        match beside_a_daemon().facts_for(caller, None, &sender) {
            Ok(Facts::Daemon(_, token)) => Some(token.unwrap_or_default()),
            Ok(Facts::Lake(_)) => panic!("a daemon is set"),
            Err(refused) => {
                assert_eq!(refused, Refused::Request(NOT_OF_THE_DAEMON.to_string()));
                None
            }
        }
    }

    #[test]
    fn only_the_person_at_the_terminal_is_lent_the_token_of_the_server() {
        let user = Caller::User(User {
            id: "u-1".into(),
            name: "olga".into(),
            role: Role::Viewer,
            environments: Vec::new(),
        });

        assert_eq!(asked_with(&Caller::Open, false, None).as_deref(), Some(OWN));
        for (caller, over_http) in [
            (Caller::Open, true),
            (Caller::Shared(Role::Admin), true),
            (Caller::Terminal(Role::Admin), false),
        ] {
            assert_eq!(asked_with(&caller, over_http, None), None, "{caller:?}");
        }
        assert_eq!(
            asked_with(&user, true, Some("kro_of_olga")).as_deref(),
            Some("kro_of_olga")
        );
        // A token of another form is none of the daemon.
        assert_eq!(asked_with(&user, true, Some("shared")).as_deref(), Some(""));
    }
}
