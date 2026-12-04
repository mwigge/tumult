//! A message of the older SSE transport waits for the stream of its session.

use std::time::Duration;

use axum::{http::StatusCode, response::Response};
use rust_mcp_sdk::{
    mcp_http::{GenericBody, GenericBodyExt},
    mcp_server::error::{TransportServerError, TransportServerResult},
};

use super::once_the_stream_runs;

/// What the SDK gives for a message: a stream error while the stream of its
/// session has not started, and 202 once it runs.
fn reply(stream_runs: bool) -> TransportServerResult<Response<GenericBody>> {
    if !stream_runs {
        return Err(TransportServerError::StreamIoError(
            "stream id does not exists or is closed!".to_string(),
        ));
    }
    Ok(GenericBody::empty().into_response(StatusCode::ACCEPTED, None))
}

#[tokio::test]
async fn a_message_waits_for_a_stream_that_starts_late() {
    let mut tries = 0;

    let result = once_the_stream_runs(
        || {
            tries += 1;
            let stream_runs = tries > 3;
            async move { reply(stream_runs) }
        },
        Duration::from_secs(5),
    )
    .await;

    let response = result.expect("the message is taken once the stream runs");
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(tries, 4, "three early tries, then the one that is taken");
}

#[tokio::test]
async fn a_message_stops_waiting_for_a_stream_that_never_starts() {
    let mut tries = 0;

    let result = once_the_stream_runs(
        || {
            tries += 1;
            async { reply(false) }
        },
        Duration::from_millis(100),
    )
    .await;

    assert!(
        matches!(result, Err(TransportServerError::StreamIoError(_))),
        "the last stream error is the answer"
    );
    assert!(
        tries > 2,
        "it tries while it waits, then once more: {tries}"
    );
}

#[tokio::test]
async fn a_message_for_a_session_that_is_not_there_is_not_tried_again() {
    let mut tries = 0;

    let result = once_the_stream_runs(
        || {
            tries += 1;
            async { Err(TransportServerError::SessionIdInvalid("gone".to_string())) }
        },
        Duration::from_secs(5),
    )
    .await;

    assert!(
        matches!(result, Err(TransportServerError::SessionIdInvalid(_))),
        "the session error is the answer"
    );
    assert_eq!(tries, 1);
}
