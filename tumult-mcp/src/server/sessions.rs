//! The sessions of the HTTP transport.
//!
//! The session manager of the SDK finds the caller of an answer by the id of
//! the request alone. Callers that share a session count their requests each
//! on their own, so two of them can use one id at the same time, and one
//! would get the answer of the other. [`Sessions`] gives each request an id
//! of its own inside the session, and puts the id of the caller back on the
//! answer. It also keeps the stream of a request with the caller that sent it.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use rmcp::model::{ClientJsonRpcMessage, JsonRpcMessage, RequestId, ServerJsonRpcMessage};
use rmcp::transport::common::server_side_http::{ServerSseMessage, SessionId};
use rmcp::transport::streamable_http_server::session::{
    local::{LocalSessionManager, LocalSessionManagerError},
    SessionManager,
};
use tokio_stream::{Stream, StreamExt};

pub(super) struct Sessions {
    sdk: LocalSessionManager,
    /// The number of the next request, over all sessions.
    next: AtomicU64,
}

impl Sessions {
    pub(super) fn new(sdk: LocalSessionManager) -> Self {
        Self {
            sdk,
            next: AtomicU64::new(0),
        }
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
    type Error = LocalSessionManagerError;
    type Transport = <LocalSessionManager as SessionManager>::Transport;

    async fn create_session(&self) -> Result<(SessionId, Self::Transport), Self::Error> {
        self.sdk.create_session().await
    }

    async fn initialize_session(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<ServerJsonRpcMessage, Self::Error> {
        self.sdk.initialize_session(id, message).await
    }

    async fn has_session(&self, id: &SessionId) -> Result<bool, Self::Error> {
        self.sdk.has_session(id).await
    }

    async fn close_session(&self, id: &SessionId) -> Result<(), Self::Error> {
        self.sdk.close_session(id).await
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
        self.sdk.accept_message(id, message).await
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

    use super::*;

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
