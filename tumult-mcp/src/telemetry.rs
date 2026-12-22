//! `OTel` instrumentation for MCP tool dispatch.

use std::collections::HashMap;

use opentelemetry::trace::{SpanKind, TraceContextExt, Tracer};
use opentelemetry::{global, KeyValue};
use tumult_otel::SpanGuard;

const TRACER: &str = "tumult-mcp";

/// Longest tool name written to a log event, in characters. Every real tool
/// name is far shorter; the name is client input, so anything longer is cut
/// rather than letting a caller write arbitrarily large log lines.
pub(crate) const MAX_LOGGED_TOOL_NAME_CHARS: usize = 64;

/// Logs a tool invocation under the `gen_ai.tool.name` key, with the
/// client-supplied name cut to [`MAX_LOGGED_TOOL_NAME_CHARS`].
pub(crate) fn log_tool_call(tool_name: &str) {
    tracing::info!(
        name: "mcp.tool.called",
        { gen_ai.tool.name = bounded_tool_name(tool_name) },
        "MCP tool call"
    );
}

/// One tool call, as its audit line says it.
pub(crate) struct Audit<'a> {
    /// Who called, or `None` for a caller the server has no token of.
    pub(crate) caller: Option<&'a crate::handler::Caller>,
    /// The name the client gave itself, made safe to keep.
    pub(crate) client: &'a str,
    pub(crate) tool: &'a str,
    pub(crate) arguments: Option<&'a serde_json::Map<String, serde_json::Value>>,
    /// `done`, `failed`, `refused`, `limited` or `invalid`.
    pub(crate) outcome: &'static str,
    pub(crate) duration: std::time::Duration,
}

/// The audit line of one tool call or resource request: who called (the
/// user, whether the user acts through an agent, and the client), the tool, a digest of the
/// arguments, the outcome and the duration. The arguments themselves are
/// never written: they may hold a secret, and a digest still tells two
/// calls apart. Nor is a token: the line names the user it found.
pub(crate) fn audit_tool_call(audit: &Audit<'_>) {
    use crate::handler::Caller;
    // Only the user of a token for MCP, over HTTP, acts through an agent.
    // Every other caller says what it is.
    let (user_id, user_name, kind) = match audit.caller {
        Some(Caller::User(user)) => (user.id.as_str(), user.name.as_str(), "user"),
        Some(Caller::Shared(_)) => ("", "shared token", "shared token"),
        Some(Caller::Terminal(_)) => ("", "terminal token", "terminal"),
        Some(Caller::Open) => ("", "open", "open"),
        None => ("", "none", "none"),
    };
    let through_agent = matches!(audit.caller, Some(Caller::User(_)));
    let duration_ms = u64::try_from(audit.duration.as_millis()).unwrap_or(u64::MAX);
    tracing::info!(
        name: "mcp.tool.audit",
        {
            enduser.id = user_id,
            enduser.name = user_name,
            mcp.through_agent = through_agent,
            mcp.caller = kind,
            mcp.client.name = audit.client,
            gen_ai.tool.name = bounded_tool_name(audit.tool),
            mcp.arguments.digest = arguments_digest(audit.arguments).as_str(),
            mcp.outcome = audit.outcome,
            duration_ms,
        },
        "MCP tool call"
    );
}

/// The SHA-256 of the arguments of a call, in hex: of their JSON with the
/// keys of every object in order, so the same arguments give the same digest.
fn arguments_digest(arguments: Option<&serde_json::Map<String, serde_json::Value>>) -> String {
    let text = arguments.map_or_else(String::new, |arguments| {
        let mut arguments = serde_json::Value::Object(arguments.clone());
        // A map keeps the order the client sent.
        arguments.sort_all_objects();
        arguments.to_string()
    });
    tumult_auth::sha256_hex(&text)
}

/// The first [`MAX_LOGGED_TOOL_NAME_CHARS`] characters of `name`.
fn bounded_tool_name(name: &str) -> &str {
    match name.char_indices().nth(MAX_LOGGED_TOOL_NAME_CHARS) {
        Some((end, _)) => &name[..end],
        None => name,
    }
}

/// Start a span for MCP tool invocation, in the `trace` its caller names
/// (W3C `traceparent` and `tracestate`), or in a trace of its own.
pub(crate) fn begin_tool_call(tool_name: &str, trace: &HashMap<String, String>) -> SpanGuard {
    let caller = tumult_otel::propagation::parse_traceparent(trace);
    let tracer = global::tracer(TRACER);
    let span = tracer
        .span_builder("mcp.tool.call")
        .with_kind(SpanKind::Server)
        .with_attributes(vec![
            KeyValue::new("mcp.tool.name", tool_name.to_string()),
            KeyValue::new("rpc.method", "tools/call"),
            KeyValue::new("rpc.system", "mcp"),
        ])
        .start_with_context(&tracer, &caller);
    SpanGuard::new(caller.with_span(span).attach())
}

/// Capture the currently-active OpenTelemetry context so it can be passed across
/// an async boundary (e.g. to `RunConfig::parent_context`).
///
/// Call this while a `SpanGuard` returned by [`begin_tool_call`] is still
/// in scope. The returned `Context` can be stored in `RunConfig` and used
/// as a parent for the `resilience.experiment` root span, linking the
/// experiment trace to the originating MCP tool call.
#[must_use]
pub(crate) fn current_context() -> opentelemetry::Context {
    opentelemetry::Context::current()
}

/// Record an `mcp.tool.completed` span event on the currently-active span,
/// mapping `success` to an `rpc.grpc.status_code` attribute (0 = OK, 2 = UNKNOWN).
pub(crate) fn event_tool_completed(tool_name: &str, success: bool) {
    let cx = opentelemetry::Context::current();
    // rpc.grpc.status_code: 0 = OK, 2 = UNKNOWN (used as generic failure)
    let grpc_status: i64 = if success { 0 } else { 2 };
    cx.span().add_event(
        "mcp.tool.completed",
        vec![
            KeyValue::new("mcp.tool.name", tool_name.to_string()),
            KeyValue::new("mcp.tool.success", success),
            KeyValue::new("rpc.grpc.status_code", grpc_status),
        ],
    );
}

/// Record an `mcp.tool.error` span event carrying the error message on the
/// currently-active span.
pub(crate) fn event_tool_error(tool_name: &str, error: &str) {
    let cx = opentelemetry::Context::current();
    cx.span().add_event(
        "mcp.tool.error",
        vec![
            KeyValue::new("mcp.tool.name", tool_name.to_string()),
            KeyValue::new("mcp.tool.error", error.to_string()),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    use opentelemetry::Value;
    use tumult_test_utils::{attribute, capture_spans, span_attribute};

    #[test]
    fn a_tool_call_is_a_server_span_named_after_the_rpc_with_the_tool_name() {
        let ((), spans) = capture_spans(|| {
            let _active = begin_tool_call("tumult_run_experiment", &HashMap::new());
        });

        assert_eq!(spans.len(), 1, "{spans:?}");
        let span = &spans[0];
        assert_eq!(span.name, "mcp.tool.call");
        assert_eq!(span.span_kind, SpanKind::Server);
        assert_eq!(
            span_attribute(span, "mcp.tool.name"),
            Some(&Value::from("tumult_run_experiment"))
        );
        assert_eq!(
            span_attribute(span, "rpc.method"),
            Some(&Value::from("tools/call"))
        );
        assert_eq!(
            span_attribute(span, "rpc.system"),
            Some(&Value::from("mcp"))
        );
    }

    #[test]
    fn a_completed_tool_call_is_an_event_with_success_and_grpc_status() {
        let ((), spans) = capture_spans(|| {
            let _active = begin_tool_call("tumult_run_experiment", &HashMap::new());
            event_tool_completed("tumult_run_experiment", true);
            event_tool_completed("tumult_run_experiment", false);
        });

        let events = &spans[0].events.events;
        assert_eq!(events.len(), 2, "{events:?}");
        for (event, success, status) in [(&events[0], true, 0_i64), (&events[1], false, 2_i64)] {
            assert_eq!(event.name, "mcp.tool.completed");
            assert_eq!(
                attribute(&event.attributes, "mcp.tool.name"),
                Some(&Value::from("tumult_run_experiment"))
            );
            assert_eq!(
                attribute(&event.attributes, "mcp.tool.success"),
                Some(&Value::Bool(success))
            );
            assert_eq!(
                attribute(&event.attributes, "rpc.grpc.status_code"),
                Some(&Value::I64(status))
            );
        }
    }

    #[test]
    fn a_tool_error_is_an_event_carrying_the_tool_and_the_message() {
        let ((), spans) = capture_spans(|| {
            let _active = begin_tool_call("tumult_analyze", &HashMap::new());
            event_tool_error("tumult_analyze", "query failed: syntax error");
        });

        let events = &spans[0].events.events;
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].name, "mcp.tool.error");
        assert_eq!(
            attribute(&events[0].attributes, "mcp.tool.name"),
            Some(&Value::from("tumult_analyze"))
        );
        assert_eq!(
            attribute(&events[0].attributes, "mcp.tool.error"),
            Some(&Value::from("query failed: syntax error"))
        );
    }

    #[test]
    fn the_context_captured_during_a_tool_call_carries_the_tool_call_span() {
        let (captured, spans) = capture_spans(|| {
            let _active = begin_tool_call("tumult_run_experiment", &HashMap::new());
            current_context().span().span_context().clone()
        });

        assert!(captured.is_valid(), "{captured:?}");
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_eq!(captured.span_id(), spans[0].span_context.span_id());
        assert_eq!(captured.trace_id(), spans[0].span_context.trace_id());
    }

    #[test]
    fn a_tool_call_is_logged_under_the_gen_ai_tool_name() {
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::INFO, || {
            log_tool_call("tumult_validate");
        });
        let called = logs.named("mcp.tool.called");
        assert_eq!(called.len(), 1, "{}", logs.raw);
        assert_eq!(called[0]["gen_ai.tool.name"], "tumult_validate");
        assert_eq!(called[0]["message"], "MCP tool call");
    }

    #[test]
    fn a_client_supplied_tool_name_is_bounded_before_it_is_logged() {
        let hostile = format!("tumult_{}\u{e9}", "x".repeat(4096));
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::INFO, || {
            log_tool_call(&hostile);
        });
        let logged = logs.events[0]["gen_ai.tool.name"].as_str().unwrap();
        assert_eq!(logged.chars().count(), MAX_LOGGED_TOOL_NAME_CHARS);
        assert!(hostile.starts_with(logged));
    }

    #[test]
    fn the_same_arguments_in_another_order_have_the_same_digest() {
        let digest = |text: &str| {
            let arguments: serde_json::Value = serde_json::from_str(text).unwrap();
            arguments_digest(arguments.as_object())
        };
        let one = digest(r#"{"a":[{"x":1,"y":{"p":1,"q":2}}],"b":2}"#);
        assert_eq!(one, digest(r#"{"b":2,"a":[{"y":{"q":2,"p":1},"x":1}]}"#));
        assert_ne!(one, digest(r#"{"a":[{"x":2,"y":{"p":1,"q":1}}],"b":2}"#));
        assert_eq!(
            digest(r#"{"b":1,"a":2}"#),
            tumult_auth::sha256_hex(r#"{"a":2,"b":1}"#)
        );
    }
}
