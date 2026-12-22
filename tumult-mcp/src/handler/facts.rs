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
