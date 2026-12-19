//! `tumult-http`: HTTP requests as a native tool, so a step that only
//! calls a URL or waits for one needs no program.
//!
//! - `check` makes one request and passes on the expected status and,
//!   when given, a rule on the body.
//! - `send` makes one request with a method, headers and a body, such as
//!   a control call of a lab.
//! - `wait_until` repeats `check` until it passes or its deadline ends.
//!
//! Each request is judged by the host rules of the tool policy
//! ([`HttpRules`]): the URL before the run and when the step starts, then
//! every address its host resolves to. The connection goes only to an
//! address that was judged, and the name is not looked up again.
//! Redirects are not followed unless the step asks; then each hop is
//! judged the same way.

use std::time::Duration;

use tumult_core::tool_policy::HttpRules;
use tumult_plugin::native::{NativeArgs, NativeArgument, NativeError, NativeExecutor};

mod arguments;
mod expect;
mod request;

pub use arguments::{
    BODY_READ_CAP, BODY_SHOWN_CAP, MAX_DEADLINE, MAX_INTERVAL, MAX_REDIRECTS, MAX_TIMEOUT,
};
pub use request::{Resolve, SystemResolver};

use arguments::{Call, CHECK_ARGUMENTS, SEND_ARGUMENTS, WAIT_ARGUMENTS};

/// The name of the plugin, as a step writes it.
pub const PLUGIN: &str = tumult_core::tool_policy::HTTP_PLUGIN;

/// The functions of `tumult-http`.
const FUNCTIONS: &[&str] = &["check", "send", "wait_until"];

/// The functions that only read.
const PROBES: &[&str] = &["check", "wait_until"];

/// `tumult-http` with the strictest host rules: a service with no
/// `http_hosts`. The executor of a run calls [`run`] with the rules of its
/// tool policy instead.
pub struct HttpExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for HttpExecutor {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn probes(&self) -> &'static [&'static str] {
        PROBES
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        match function {
            "check" => CHECK_ARGUMENTS,
            "send" => SEND_ARGUMENTS,
            "wait_until" => WAIT_ARGUMENTS,
            _ => &[],
        }
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        run(function, args, &HttpRules::strict(), &SystemResolver).await
    }
}

/// Run `function` of `tumult-http` with `args`, under `rules`, looking
/// names up with `resolver`. The output is one JSON object: the host and
/// port, the status, the time in milliseconds and at most
/// [`BODY_SHOWN_CAP`] bytes of the body.
///
/// # Errors
///
/// Returns an error for an unknown function, an argument that is not
/// valid, a request the rules refuse, a request that fails, and a response
/// that does not pass. Its words hold no URL, header or body of the step.
pub async fn run(
    function: &str,
    args: &NativeArgs,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<String, NativeError> {
    if !FUNCTIONS.contains(&function) {
        return Err(NativeError::unknown_function(PLUGIN, function, FUNCTIONS));
    }
    let call = Call::parse(function, args)?;
    let url = rules
        .judge_url(&call.url, call.carries)
        .map_err(|rule| NativeError::Failed(rule.to_string()))?;
    if function == "wait_until" {
        return wait_until(&call, &url, rules, resolver)
            .await
            .map_err(NativeError::Failed);
    }
    let answer = request::perform(&call, &url, rules, resolver)
        .await
        .map_err(|failure| NativeError::Failed(failure.to_string()))?;
    call.judge(&answer, 1).map_err(NativeError::Failed)
}

/// Repeat the check of `call` every interval until it passes, or fail with
/// the last reason when the deadline ends. A refusal of the host rules
/// ends it at once.
async fn wait_until(
    call: &Call,
    url: &url::Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + call.deadline;
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let attempt = tokio::time::timeout(left, request::perform(call, url, rules, resolver));
        let reason = match attempt.await {
            Ok(Ok(answer)) => match call.judge(&answer, attempts) {
                Ok(output) => return Ok(output),
                Err(reason) => reason,
            },
            Ok(Err(request::Failure::Refused(rule))) => return Err(rule.to_string()),
            Ok(Err(request::Failure::Failed(reason))) => reason,
            Err(_) => "the request did not end before the deadline".to_string(),
        };
        if tokio::time::Instant::now() + call.interval >= deadline {
            return Err(format!(
                "wait_until did not pass within {} s after {attempts} attempts; the last: {reason}",
                call.deadline.as_secs_f64()
            ));
        }
        tokio::time::sleep(call.interval).await;
    }
}

/// The time since `started`, in whole milliseconds.
fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
