//! `tumult-http`: HTTP requests as a native tool, so a step that only
//! calls a URL or waits for one needs no program.
//!
//! - `check` makes one request and passes on the expected status and,
//!   when given, a rule on the body.
//! - `send` makes one request with a method, headers and a body, such as
//!   a control call of a lab.
//! - `wait_until` repeats `check` until it passes or its deadline ends.
//! - `sample` sends from 2 to 20 requests one after another and gives
//!   their times. It is not a load tool: a load is a `load:` block.
//!
//! Each request is judged by the host rules of the tool policy
//! ([`HttpRules`]): the URL before the run and when the step starts, then
//! every address its host resolves to. The connection goes only to an
//! address that was judged, and the name is not looked up again.
//! Redirects are not followed unless the step asks; then each hop is
//! judged the same way.

use std::sync::Arc;
use std::time::Duration;

use tumult_core::tool_policy::HttpRules;
use tumult_plugin::native::{NativeArgs, NativeArgument, NativeError, NativeExecutor};
use tumult_plugin::Layer;

mod arguments;
mod expect;
mod guard;
mod layer;
mod request;
mod sample;

pub use arguments::{
    BODY_READ_CAP, BODY_SHOWN_CAP, MAX_DEADLINE, MAX_INTERVAL, MAX_REDIRECTS, MAX_TIMEOUT,
    MIN_INTERVAL, SAMPLE_COUNT, SAMPLE_GAP_MS,
};
pub use guard::{client_at_judged, read_at_most, NoClient, Resolve, SystemResolver};

use arguments::Call;

/// The name of the plugin, as a step writes it.
pub const PLUGIN: &str = tumult_core::tool_policy::HTTP_PLUGIN;

/// The functions of `tumult-http`.
const FUNCTIONS: &[&str] = &["check", "send", "wait_until", "sample"];

/// The functions that only read.
const PROBES: &[&str] = &["check", "wait_until", "sample"];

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

    /// What the path says: a service that answers on `/health` speaks about
    /// itself, and any other path is what a user asks for.
    fn layer(&self, _function: &str, args: &NativeArgs) -> Option<Layer> {
        layer::of_url(args.get("url")?.as_str()?)
    }

    fn layer_note(&self, _function: &str) -> Option<&'static str> {
        Some(layer::NOTE)
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        arguments::declared(function)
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
        // The name may be filled in: it is not shown.
        return Err(NativeError::Failed(
            "tumult-http has no such function (it has check, send, wait_until and sample)".into(),
        ));
    }
    // The URL is judged before any other argument is read, so a step the
    // rules refuse says only that.
    let url = arguments::text(args, "url")?.ok_or_else(|| NativeError::MissingArgument {
        argument: "url".into(),
    })?;
    let mut url = rules
        .judge_url(&url, tumult_core::tool_policy::carries_server_value(args))
        .map_err(|rule| NativeError::Failed(rule.to_string()))?;
    let call = Arc::new(Call::parse(function, args)?);
    if let Some(digits) = call.pad_path {
        // Only the path grows: the host the rules judged stays.
        let padded = format!("{}{}", url.path(), "9".repeat(digits));
        url.set_path(&padded);
    }
    match function {
        "wait_until" => wait_until(&call, &url, rules, resolver).await,
        "sample" => sample::sample(&call, &url, rules, resolver).await,
        _ => once(&call, &url, rules, resolver).await,
    }
    .map_err(NativeError::Failed)
}

/// Whether `args` are what `function` takes, as [`run`] reads them: the
/// check before a run judges a step with the same code. The URL is judged
/// as text here; its host is judged by the rules of the run.
///
/// # Errors
///
/// Returns the error [`run`] would give for an argument of the wrong type
/// or outside its limits.
pub fn check_arguments(function: &str, args: &NativeArgs) -> Result<(), NativeError> {
    arguments::text(args, "url")?;
    Call::parse(function, args).map(drop)
}

/// The words of a step that ran past its `timeout_s`.
const PAST_THE_TIMEOUT: &str = "the step did not end within its timeout_s";

/// One request of `call`, judged, all within its `timeout_s`.
async fn once(
    call: &Arc<Call>,
    url: &url::Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<String, String> {
    let started = tokio::time::Instant::now();
    // The request ends at the same timeout by itself, with words of its own.
    let answer = request::perform(call, url, rules, resolver)
        .await
        .map_err(|failure| failure.to_string())?;
    judged_in_time(call, answer, started).await
}

/// The judge of the one `answer` of a step that started at `started`, which
/// ends when the `timeout_s` of the step is over.
async fn judged_in_time(
    call: &Arc<Call>,
    answer: request::Answer,
    started: tokio::time::Instant,
) -> Result<String, String> {
    tokio::time::timeout_at(started + call.timeout, judged(call, answer, 1))
        .await
        .map_err(|_| PAST_THE_TIMEOUT.to_string())?
}

/// The judge of `answer`, on a thread of its own: its rules are bounded,
/// but take up to a few tenths of a second. The caller bounds the wait. A
/// thread of its own, not the blocking pool, so that a runtime which ends
/// at the timeout does not wait for it and no pool of the service is held.
async fn judged(
    call: &Arc<Call>,
    answer: request::Answer,
    attempts: u32,
) -> Result<String, String> {
    let call = Arc::clone(call);
    let (sent, verdict) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("tumult-http-judge".into())
        .spawn(move || {
            // The caller may have gone at its timeout: nothing to do then.
            let _ = sent.send(call.judge(&answer, attempts));
        })
        .map_err(|_| "the rules on the response could not run".to_string())?;
    verdict
        .await
        .map_err(|_| "the rules on the response could not run".to_string())?
}

/// Why one check of `wait_until` did not pass.
enum Missed {
    /// The host rules refuse the request: the wait ends.
    Refused(String),
    /// The check failed or did not pass: the wait goes on.
    Reason(String),
}

/// Repeat the check of `call` every interval until it passes, or fail with
/// the last reason when the deadline ends. A refusal of the host rules
/// ends it at once. Each check, its rules on the body included, ends by
/// the deadline.
async fn wait_until(
    call: &Arc<Call>,
    url: &url::Url,
    rules: &HttpRules,
    resolver: &dyn Resolve,
) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + call.deadline;
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let check = async {
            match request::perform(call, url, rules, resolver).await {
                Ok(answer) => judged(call, answer, attempts).await.map_err(Missed::Reason),
                Err(request::Failure::Refused(rule)) => Err(Missed::Refused(rule.to_string())),
                Err(request::Failure::Failed(reason)) => Err(Missed::Reason(reason)),
            }
        };
        let reason = match tokio::time::timeout(left, check).await {
            Ok(Ok(output)) => return Ok(output),
            Ok(Err(Missed::Refused(rule))) => return Err(rule),
            Ok(Err(Missed::Reason(reason))) => reason,
            Err(_) => "the check did not end before the deadline".to_string(),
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
