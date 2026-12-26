//! Which facts a caller may read, and the resources that hold them.

use std::sync::Arc;

use rmcp::model::{ReadResourceResult, RequestMetaObject, ResourceContents};
use rmcp::ErrorData;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use super::{authorization, client_name, Caller, Sender, TumultHandler};
use crate::facts::places::{Place, FACT_MIME};
use crate::facts::{self, Answer, Facts, Refused, Source, CALL_TIME};
use crate::server::lanes::{PerKey, Slot};

/// Why a caller with a token the daemon does not know gets no facts.
const NOT_OF_THE_DAEMON: &str = "the facts come from the daemon, which does not know this token. \
     Use a token for MCP of your own user (POST /api/tokens with \"kind\": \"mcp\")";

/// The calls that read facts at once, for all callers.
const FACTS_AT_ONCE: usize = 10;

/// Of those, the calls of one caller.
const FACTS_OF_ONE_CALLER: usize = 4;

/// The places of the calls that read facts. A call holds one while it waits
/// for the source, which may be slow. They are apart from the places of the
/// other tools, so a slow source holds up no run and no other tool, and one
/// caller can not take them all.
pub(crate) struct FactsPlaces {
    all: Arc<Semaphore>,
    of_one: Arc<PerKey>,
}

/// A place, for as long as the call reads.
pub(super) struct FactsPlace {
    _all: OwnedSemaphorePermit,
    _of_one: Slot,
}

impl Default for FactsPlaces {
    fn default() -> Self {
        Self {
            all: Arc::new(Semaphore::new(FACTS_AT_ONCE)),
            of_one: Arc::new(PerKey::new(FACTS_OF_ONE_CALLER)),
        }
    }
}

impl FactsPlaces {
    /// A place for `caller`, waited for until `deadline`: the time a call
    /// waits is part of the time it has.
    ///
    /// # Errors
    ///
    /// Returns [`Refused::Late`] when no place came in time.
    pub(super) async fn take(
        &self,
        caller: &Caller,
        deadline: Instant,
    ) -> Result<FactsPlace, Refused> {
        let key = match caller.user() {
            Some(user) => format!("user {}", user.id),
            None => "no user".to_string(),
        };
        let of_one = self
            .of_one
            .take(&key, deadline)
            .await
            .ok_or(Refused::Late)?;
        let all = tokio::time::timeout_at(deadline, Arc::clone(&self.all).acquire_owned())
            .await
            .map_err(|_| Refused::Late)?
            .map_err(|_| Refused::Source("the server is ending".to_string()))?;
        Ok(FactsPlace {
            _all: all,
            _of_one: of_one,
        })
    }
}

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
        let deadline = Instant::now() + CALL_TIME;
        let daemon = match &self.facts {
            // The lake has every environment. Only a daemon names a user
            // with environments, and then it answers; never here.
            Source::Lake if caller.user().is_some_and(|u| !u.environments.is_empty()) => {
                return Err(Refused::Request(NOT_OF_THE_DAEMON.to_string()))
            }
            Source::Lake => return Ok(Facts::of_the_lake(deadline)),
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
        let client = client_name(sender.client.as_deref());
        Ok(Facts::of_the_daemon(daemon, token, deadline).through(client))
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
        let answer = self
            .answer_at(place, caller, meta, sender)
            .await
            .map_err(|refused| match refused {
                Refused::Request(reason) => ErrorData::invalid_params(reason, None),
                other => ErrorData::internal_error(other.told(), None),
            })?;
        let text = self.said_to_the_caller(answer.into_text());
        let contents = ResourceContents::text(text, place.uri()).with_mime_type(FACT_MIME);
        Ok(ReadResourceResult::new(vec![contents]))
    }

    /// The fact at `place`. The catalog and the policy are those of this
    /// server: a caller who gets no other facts may still read them, and
    /// they wait for no source.
    async fn answer_at(
        &self,
        place: &Place,
        caller: &Caller,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> Result<Answer, Refused> {
        match place {
            Place::FaultCatalog => return facts::fault_catalog(),
            Place::Faults(plugin) => return facts::faults_of(plugin),
            Place::ToolPolicy => return facts::tool_policy(),
            _ => {}
        }
        let facts = self.facts_for(caller, meta, sender)?;
        let _place = self.facts_places.take(caller, facts.deadline()).await?;
        match place {
            Place::DrDue => facts::dr_due(&facts).await,
            Place::GameDayBoard => facts::gameday_board(&facts).await,
            Place::GameDayScoreboard(id) => facts::gameday_scoreboard(&facts, id).await,
            Place::Risk(id) => facts::risk(&facts, id).await,
            Place::Run(id) => facts::run_findings(&facts, id).await,
            Place::Draft(id) => facts::stored_draft(&facts, id).await,
            Place::StarNode(id) => facts::star_node(&facts, id).await,
            Place::FaultCatalog | Place::Faults(_) | Place::ToolPolicy => {
                Err(Refused::Request("this fact is of the server".to_string()))
            }
        }
    }
}

/// The token of the daemon in an `Authorization` value.
fn token_in(authorization: Option<&str>) -> Option<String> {
    authorization?
        .strip_prefix("Bearer ")
        .filter(|token| token.starts_with("kro_"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::{McpAuth, Role, User};
    use tumult_test_utils::EnvGuard;

    const OWN: &str = "kro_of_the_person_at_the_terminal";

    /// A server on a terminal beside a daemon, with the token of its person.
    fn beside_a_daemon() -> TumultHandler {
        let mut env = EnvGuard::lock();
        env.set("TUMULT_DAEMON_URL", "http://127.0.0.1:1")
            .set("TUMULT_DAEMON_TOKEN", OWN);
        let mut handler = TumultHandler::with_auth(std::env::temp_dir(), McpAuth::none());
        handler.facts = Source::from_env(true).expect("no link is set");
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
        let handler = beside_a_daemon();
        let asked = handler.facts_for(caller, None, &sender);
        match asked {
            Ok(facts) => Some(facts.token().expect("a daemon is set").to_string()),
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

    #[tokio::test]
    async fn one_caller_takes_four_places_of_ten_and_waits_no_longer_than_its_call() {
        let places = FactsPlaces::default();
        let user = |id: &str| {
            Caller::User(User {
                id: id.into(),
                name: id.into(),
                role: Role::Viewer,
                environments: Vec::new(),
            })
        };
        let soon = || Instant::now() + std::time::Duration::from_millis(50);
        let mut held = Vec::new();
        for id in ["a", "b"] {
            for _ in 0..FACTS_OF_ONE_CALLER {
                held.push(places.take(&user(id), soon()).await.expect("a place"));
            }
            assert!(matches!(
                places.take(&user(id), soon()).await,
                Err(Refused::Late)
            ));
        }
        held.push(places.take(&user("c"), soon()).await.expect("another user"));
        held.push(places.take(&Caller::Open, soon()).await.expect("no user"));
        assert_eq!(held.len(), FACTS_AT_ONCE);
        assert!(matches!(
            places.take(&user("d"), soon()).await,
            Err(Refused::Late)
        ));
        held.pop();
        assert!(places.take(&user("d"), soon()).await.is_ok());
    }
}
