//! The sessions of the HTTP transport.
//!
//! The session manager of the SDK finds the caller of an answer by the id of
//! the request alone. Callers that share a session count their requests each
//! on their own, so two of them can use one id at the same time, and one
//! would get the answer of the other. [`Sessions`] gives each request an id
//! of its own inside the session, and puts the id of the caller back on the
//! answer. It also keeps the stream of a request with the caller that sent it.
//!
//! A session holds memory until it ends, so [`Sessions`] bounds how many are
//! open: for each caller, and in all. The SDK opens a session without a word
//! of who asks, so the gate runs each request inside [`of_caller`].

use std::collections::HashMap;
use std::future::Future;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, MutexGuard, OnceLock, PoisonError,
};
use std::time::Duration;

use rmcp::model::{ClientJsonRpcMessage, JsonRpcMessage, RequestId, ServerJsonRpcMessage};
use rmcp::transport::common::server_side_http::{ServerSseMessage, SessionId};
use rmcp::transport::streamable_http_server::session::{
    local::{LocalSessionManager, LocalSessionManagerError},
    SessionManager,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_stream::{Stream, StreamExt};

use super::lanes::{PerKey, Slot};
use super::settings::bound;

/// How long a session stays open with no request, no answer the client waits
/// for and no stream it holds: 30 minutes. A session keeps nothing the client
/// can lose, and the client opens a new one when its next request gets 404.
pub(super) const IDLE_SESSION: Duration = Duration::from_secs(30 * 60);

/// The setting that bounds the sessions one caller has open.
const PER_CALLER_ENV: &str = "TUMULT_MCP_SESSIONS_PER_USER";
/// The sessions one caller has open at most, without the setting.
const PER_CALLER: usize = 64;
/// The setting that bounds the sessions of all callers.
const IN_ALL_ENV: &str = "TUMULT_MCP_SESSIONS";
/// The sessions of all callers at most, without the setting. An open session
/// takes less than 100 kB: these take less than 100 MB, and one caller has a
/// sixteenth of them.
const IN_ALL: usize = 1024;

/// Why one more session is refused, with the bound that is reached.
#[derive(Debug, Clone, Copy, thiserror::Error)]
pub(super) enum Full {
    /// The caller has too many open.
    #[error(
        "You have {0} MCP sessions open, the most for one user. End one you no longer need: \
         send DELETE /mcp with its Mcp-Session-Id. Or try again later: a session that is not \
         used for {minutes} minutes ends by itself",
        minutes = IDLE_SESSION.as_secs() / 60
    )]
    Caller(usize),
    /// All callers together have.
    #[error("The server has {0} MCP sessions open, the most it keeps. Try again later")]
    Server(usize),
}

/// Why the session manager did not do what the transport asked.
#[derive(Debug, thiserror::Error)]
pub(super) enum SessionsError {
    #[error(transparent)]
    Full(#[from] Full),
    #[error(transparent)]
    Sdk(#[from] LocalSessionManagerError),
}

/// Who sent the request that runs now.
struct Asker {
    key: String,
    /// Why the request got no session.
    refused: OnceLock<Full>,
}

tokio::task_local! {
    static ASKER: Arc<Asker>;
}

/// The answer to `request` of the caller with the key `key`. A session it
/// opens counts for that caller.
///
/// # Errors
///
/// Returns the bound that refused the request a session.
pub(super) async fn of_caller<T>(key: String, request: impl Future<Output = T>) -> Result<T, Full> {
    let asker = Arc::new(Asker {
        key,
        refused: OnceLock::new(),
    });
    let answer = ASKER.scope(Arc::clone(&asker), request).await;
    asker.refused.get().map_or(Ok(answer), |full| Err(*full))
}

/// The place of an open session. It comes back when it drops.
struct Place {
    _caller: Slot,
    _server: OwnedSemaphorePermit,
}

pub(super) struct Sessions {
    sdk: LocalSessionManager,
    /// The number of the next request, over all sessions.
    next: AtomicU64,
    per_caller: Arc<PerKey>,
    most_per_caller: usize,
    in_all: Arc<Semaphore>,
    most_in_all: usize,
    /// The place of each open session.
    places: Mutex<HashMap<SessionId, Place>>,
}

impl Sessions {
    /// Sessions of `sdk`, with the bounds of the environment.
    pub(super) fn new(sdk: LocalSessionManager) -> Self {
        let most_per_caller = bound(PER_CALLER_ENV, PER_CALLER);
        let most_in_all = bound(IN_ALL_ENV, IN_ALL);
        Self {
            sdk,
            next: AtomicU64::new(0),
            per_caller: Arc::new(PerKey::new(most_per_caller)),
            most_per_caller,
            in_all: Arc::new(Semaphore::new(most_in_all)),
            most_in_all,
            places: Mutex::default(),
        }
    }

    /// A place for one more session of the caller with the key `key`.
    fn place(&self, key: &str) -> Result<Place, Full> {
        let caller = self
            .per_caller
            .try_take(key)
            .ok_or(Full::Caller(self.most_per_caller))?;
        let server = Arc::clone(&self.in_all)
            .try_acquire_owned()
            .map_err(|_| Full::Server(self.most_in_all))?;
        Ok(Place {
            _caller: caller,
            _server: server,
        })
    }

    fn places(&self) -> MutexGuard<'_, HashMap<SessionId, Place>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn own_id(&self, id: RequestId) -> RequestId {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        RequestId::String(format!("{number} {}", id.into_json_value()).into())
    }
}

/// The id a caller gave its request, from the one [`Sessions::own_id`] made
/// of it. Any other id stays as it is.
fn id_of_caller(id: &RequestId) -> RequestId {
    let RequestId::String(own) = id else {
        return id.clone();
    };
    own.split_once(' ')
        .and_then(|(_, id)| serde_json::from_str(id).ok())
        .unwrap_or_else(|| id.clone())
}

/// The event with the id of the caller on its answer.
fn for_caller(mut event: ServerSseMessage) -> ServerSseMessage {
    match event.message.as_mut().map(Arc::make_mut) {
        Some(JsonRpcMessage::Response(answer)) => answer.id = id_of_caller(&answer.id),
        Some(JsonRpcMessage::Error(answer)) => {
            answer.id = answer.id.as_ref().map(id_of_caller);
        }
        _ => {}
    }
    event
}

impl SessionManager for Sessions {
    type Error = SessionsError;
    type Transport = <LocalSessionManager as SessionManager>::Transport;

    async fn create_session(&self) -> Result<(SessionId, Self::Transport), Self::Error> {
        let asker = ASKER.try_with(Arc::clone).ok();
        let key = asker.as_ref().map_or("", |asker| asker.key.as_str());
        let place = self.place(key).inspect_err(|full| {
            if let Some(asker) = &asker {
                asker.refused.get_or_init(|| *full);
            }
        })?;
        let (id, transport) = self.sdk.create_session().await?;
        self.places().insert(id.clone(), place);
        Ok((id, transport))
    }

    async fn initialize_session(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<ServerJsonRpcMessage, Self::Error> {
        Ok(self.sdk.initialize_session(id, message).await?)
    }

    async fn has_session(&self, id: &SessionId) -> Result<bool, Self::Error> {
        Ok(self.sdk.has_session(id).await?)
    }

    /// The SDK closes each session here, however it ends: the client ends
    /// it, it is idle for too long, or its handshake fails.
    async fn close_session(&self, id: &SessionId) -> Result<(), Self::Error> {
        let closed = self.sdk.close_session(id).await;
        self.places().remove(id);
        Ok(closed?)
    }

    async fn create_stream(
        &self,
        id: &SessionId,
        mut message: ClientJsonRpcMessage,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        if let JsonRpcMessage::Request(request) = &mut message {
            request.id = self.own_id(request.id.clone());
        }
        Ok(self.sdk.create_stream(id, message).await?.map(for_caller))
    }

    /// A notice that cancels a request names the id of the caller, which no
    /// request has in here. The request runs on and gets its answer, as a
    /// tool does not stop halfway.
    async fn accept_message(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<(), Self::Error> {
        Ok(self.sdk.accept_message(id, message).await?)
    }

    async fn create_standalone_stream(
        &self,
        id: &SessionId,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        Ok(self.sdk.create_standalone_stream(id).await?.map(for_caller))
    }

    /// A new stream, whatever event the client names. The SDK would hand it
    /// the stream of the request the event belongs to, also when another
    /// caller sent that request and still waits for the answer.
    async fn resume(
        &self,
        id: &SessionId,
        _last_event_id: String,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        self.create_standalone_stream(id).await
    }
}

#[cfg(test)]
mod tests {
    use rmcp::model::{ErrorData, JsonRpcError};
    use rmcp::transport::Transport;
    use serde_json::json;
    use tumult_test_utils::EnvGuard;

    use super::*;

    #[test]
    fn a_caller_has_64_sessions_and_the_server_1024_unless_the_settings_say_otherwise() {
        let mut env = EnvGuard::lock();
        let bounds = || {
            let sessions = Sessions::new(LocalSessionManager::default());
            (sessions.most_per_caller, sessions.most_in_all)
        };
        env.remove("TUMULT_MCP_SESSIONS_PER_USER");
        env.remove("TUMULT_MCP_SESSIONS");
        assert_eq!(bounds(), (64, 1024));
        env.set("TUMULT_MCP_SESSIONS_PER_USER", "3");
        env.set("TUMULT_MCP_SESSIONS", "5");
        assert_eq!(bounds(), (3, 5));
        env.set("TUMULT_MCP_SESSIONS_PER_USER", "0");
        env.set("TUMULT_MCP_SESSIONS", "many");
        assert_eq!(bounds(), (64, 1024));
        // A number a semaphore can not hold does not stop the start.
        env.set("TUMULT_MCP_SESSIONS_PER_USER", usize::MAX.to_string());
        assert_eq!(bounds(), (Semaphore::MAX_PERMITS, 1024));
    }

    #[test]
    fn each_request_gets_an_id_of_its_own_and_the_answer_the_one_of_the_caller() {
        let sessions = Sessions::new(LocalSessionManager::default());
        let ids = [
            RequestId::Number(-7),
            RequestId::String("7".into()),
            RequestId::String("1 \"two\" 3".into()),
            RequestId::String("".into()),
        ];
        for id in ids {
            let (first, second) = (sessions.own_id(id.clone()), sessions.own_id(id.clone()));
            assert_ne!(first, second);
            assert_eq!(
                [id_of_caller(&first), id_of_caller(&second)],
                [id.clone(), id]
            );
        }
    }

    #[test]
    fn an_id_the_server_did_not_make_stays_as_it_is() {
        for id in [RequestId::Number(7), RequestId::String("a b".into())] {
            assert_eq!(id_of_caller(&id), id);
        }
    }

    #[test]
    fn an_error_goes_to_the_caller_with_its_own_id() {
        let error = |id| {
            let error = JsonRpcError::new(id, ErrorData::internal_error("no", None));
            ServerSseMessage::from_message(JsonRpcMessage::Error(error))
        };
        let own = Sessions::new(LocalSessionManager::default()).own_id(RequestId::Number(7));
        for (id, of_caller) in [(Some(own), Some(RequestId::Number(7))), (None, None)] {
            let Some(message) = for_caller(error(id)).message else {
                panic!("the event keeps its message");
            };
            let JsonRpcMessage::Error(error) = &*message else {
                panic!("the message is still an error: {message:?}");
            };
            assert_eq!(error.id, of_caller);
        }
    }

    #[tokio::test]
    async fn a_notice_of_a_client_reaches_the_server() {
        let message = |value| serde_json::from_value::<ClientJsonRpcMessage>(value).unwrap();
        let sessions = Sessions::new(LocalSessionManager::default());
        let (id, mut transport) = sessions.create_session().await.unwrap();
        let opening = message(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" } } }));
        let answer = async {
            transport.receive().await.expect("the handshake");
            let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": {} });
            let answer = serde_json::from_value(answer).unwrap();
            transport.send(answer).await.unwrap();
        };
        let (opened, ()) = tokio::join!(sessions.initialize_session(&id, opening), answer);
        opened.unwrap();

        let notice = message(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        sessions.accept_message(&id, notice).await.unwrap();
        let received = transport.receive().await.expect("the notice");
        assert!(
            matches!(received, JsonRpcMessage::Notification(_)),
            "{received:?}"
        );
    }
}
