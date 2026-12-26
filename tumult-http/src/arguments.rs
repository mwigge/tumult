//! The arguments of the functions of `tumult-http`: what each one means,
//! the bounds, and how a step's arguments become one call.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};
use reqwest::Method;
use tumult_core::tool_policy::{is_a_control_argument, CARRIES_SERVER_VALUE};
use tumult_plugin::native::{NativeArgs, NativeArgument, NativeError};

use crate::expect::{BodyRules, StatusRule};

/// The most of a response body that is read; a rule on the body judges
/// this part. 1 MiB.
pub const BODY_READ_CAP: usize = 1024 * 1024;

/// The most of a response body that the output shows. 4096 bytes.
pub const BODY_SHOWN_CAP: usize = 4096;

/// The longest a request may take, from the connect to the end of the
/// body: `timeout_s` may not be more.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);

/// The time of a request when the step gives no `timeout_s`.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest a connect may take. A shorter `timeout_s` is the bound.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// The longest pause between two checks of `wait_until`.
pub const MAX_INTERVAL: Duration = Duration::from_secs(60);

/// The shortest pause between two checks of `wait_until`: one step makes
/// at most two requests a second.
pub const MIN_INTERVAL: Duration = Duration::from_millis(500);

/// The pause between two checks when the step gives no `interval_s`.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);

/// The longest `wait_until` may wait.
pub const MAX_DEADLINE: Duration = Duration::from_secs(900);

/// How long `wait_until` waits when the step gives no `deadline_s`.
const DEFAULT_DEADLINE: Duration = Duration::from_secs(30);

/// The most redirects a request follows when it follows them.
pub const MAX_REDIRECTS: usize = 5;

const fn argument(
    name: &'static str,
    kind: &'static str,
    required: bool,
    meaning: &'static str,
) -> NativeArgument {
    NativeArgument {
        name,
        kind,
        required,
        meaning,
    }
}

/// The arguments `check` takes. `send` takes them too, and `wait_until`
/// all but the last.
const REQUEST: [NativeArgument; 14] = [
    argument(
        "url",
        "text",
        true,
        "an http or https URL, without a user or password",
    ),
    argument(
        "method",
        "text",
        false,
        "GET, HEAD, POST, PUT, PATCH, DELETE or OPTIONS",
    ),
    argument(
        "headers",
        "object of text",
        false,
        "request headers, name to value",
    ),
    argument("body", "text", false, "the request body as text"),
    argument(
        "json",
        "any JSON value",
        false,
        "the request body as JSON; not with body",
    ),
    argument(
        "expect_status",
        "number, text or list",
        false,
        "the status that passes: 200, \"2xx\" or a list; default \"2xx\"",
    ),
    argument(
        "body_contains",
        "text",
        false,
        "the body must hold this text",
    ),
    argument(
        "body_regex",
        "text",
        false,
        "the body must match this regular expression",
    ),
    argument(
        "json_pointer",
        "text",
        false,
        "a JSON pointer into the body, such as /status",
    ),
    argument(
        "json_equals",
        "any JSON value",
        false,
        "the value at json_pointer must equal this",
    ),
    argument(
        "response_headers",
        "list of text",
        false,
        "the response headers the output shows",
    ),
    argument(
        "follow_redirects",
        "true or false",
        false,
        "follow up to 5 redirects; default false",
    ),
    argument(
        "timeout_s",
        "number",
        false,
        "seconds for the whole request; default 10, at most 60",
    ),
    argument(
        "pad_path",
        "whole number",
        false,
        "digits 9 to add to the end of the path, to ask with a far too long URL; at most 60000",
    ),
];

/// The arguments `function` declares: `check` and `send` take the same.
pub(crate) fn declared(function: &str) -> &'static [NativeArgument] {
    match function {
        "check" | "send" => &REQUEST,
        "wait_until" => WAIT_ARGUMENTS,
        "sample" => SAMPLE_ARGUMENTS,
        _ => &[],
    }
}

const WAIT_ARGUMENTS: &[NativeArgument] = &[
    REQUEST[0],
    REQUEST[1],
    REQUEST[2],
    REQUEST[3],
    REQUEST[4],
    REQUEST[5],
    REQUEST[6],
    REQUEST[7],
    REQUEST[8],
    REQUEST[9],
    REQUEST[10],
    REQUEST[11],
    REQUEST[12],
    argument(
        "interval_s",
        "number",
        false,
        "seconds between two checks; default 1, at most 60",
    ),
    argument(
        "deadline_s",
        "number",
        false,
        "seconds to wait in all; default 30, at most 900",
    ),
];

/// The arguments of `sample`: the URL, the status that counts as
/// expected and the time of one request, and how many requests and how
/// far apart. No method, header, body or body rule: a sample only reads.
const SAMPLE_ARGUMENTS: &[NativeArgument] = &[
    REQUEST[0],
    REQUEST[5],
    REQUEST[12],
    argument(
        "count",
        "whole number",
        false,
        "requests to send, one after another; default 8, from 2 to 20",
    ),
    argument(
        "gap_ms",
        "whole number",
        false,
        "milliseconds between two requests; default 100, from 50 to 1000",
    ),
];

/// The fewest and the most requests of one `sample`.
pub const SAMPLE_COUNT: std::ops::RangeInclusive<u64> = 2..=20;

/// The shortest and the longest gap of `sample`, in milliseconds.
pub const SAMPLE_GAP_MS: std::ops::RangeInclusive<u64> = 50..=1000;

/// The requests of a `sample` without `count`.
const DEFAULT_SAMPLE_COUNT: u64 = 8;

/// The gap of a `sample` without `gap_ms`, in milliseconds.
const DEFAULT_SAMPLE_GAP_MS: u64 = 100;

/// The most characters `pad_path` adds: with a URL of a usual length in
/// front, the whole is still a request that the client can send.
pub const MAX_PAD_PATH: u64 = 60_000;

/// The body of a request.
#[derive(Debug, Clone)]
pub(crate) enum Body {
    Text(String),
    Json(serde_json::Value),
}

/// One call of a function, its arguments read and checked.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) method: Method,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Option<Body>,
    pub(crate) expect: Vec<StatusRule>,
    pub(crate) body_rules: BodyRules,
    pub(crate) response_headers: Vec<HeaderName>,
    pub(crate) follow_redirects: bool,
    pub(crate) timeout: Duration,
    /// The digits to add to the end of the path of the URL.
    pub(crate) pad_path: Option<usize>,
    pub(crate) interval: Duration,
    pub(crate) deadline: Duration,
    /// The requests of `sample`.
    pub(crate) count: usize,
    /// The pause between two requests of `sample`.
    pub(crate) gap: Duration,
    /// Whether the fill marked a value from a secret or from a
    /// configuration value of type env in the step.
    pub(crate) carries: bool,
}

impl Call {
    /// The call of `function`, one of the functions of the plugin, with
    /// `args`. An argument that the function does not declare is refused.
    /// An error names a declared argument and never a value; an argument
    /// it does not take is counted, not named, as its name may be filled
    /// in. The service log keeps the names.
    pub(crate) fn parse(function: &str, args: &NativeArgs) -> Result<Self, NativeError> {
        let declared = declared(function);
        let mut unknown: Vec<&String> = args
            .keys()
            .filter(|name| {
                !(declared
                    .iter()
                    .any(|argument| argument.name == name.as_str())
                    || name.as_str() == CARRIES_SERVER_VALUE
                    || is_a_control_argument(name))
            })
            .collect();
        if !unknown.is_empty() {
            unknown.sort();
            tracing::debug!(
                name: "http.arguments.unknown",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { arguments = ?unknown },
                "an HTTP step gives arguments its function does not take"
            );
            let count = match unknown.len() {
                1 => "1 argument".to_string(),
                more => format!("{more} arguments"),
            };
            return Err(NativeError::Failed(format!(
                "the step gives {count} that {function} does not take; see tumult discover \
                 --plugin tumult-http"
            )));
        }
        let body = body(args)?;
        let default_method = if function == "send" {
            Method::POST
        } else {
            Method::GET
        };
        Ok(Self {
            method: method(args)?.unwrap_or(default_method),
            headers: headers(args, body.as_ref())?,
            body,
            expect: StatusRule::parse_all(args.get("expect_status"))?,
            body_rules: BodyRules::parse(args)?,
            response_headers: response_headers(args)?,
            follow_redirects: flag(args, "follow_redirects")?,
            timeout: seconds(args, "timeout_s", DEFAULT_TIMEOUT, None, MAX_TIMEOUT)?,
            pad_path: given(args, "pad_path")
                .map(|_| whole(args, "pad_path", 0, 0..=MAX_PAD_PATH))
                .transpose()?
                .and_then(|digits| usize::try_from(digits).ok()),
            interval: seconds(
                args,
                "interval_s",
                DEFAULT_INTERVAL,
                Some(MIN_INTERVAL),
                MAX_INTERVAL,
            )?,
            deadline: seconds(args, "deadline_s", DEFAULT_DEADLINE, None, MAX_DEADLINE)?,
            count: usize::try_from(whole(args, "count", DEFAULT_SAMPLE_COUNT, SAMPLE_COUNT)?)
                .unwrap_or(usize::MAX),
            gap: Duration::from_millis(whole(
                args,
                "gap_ms",
                DEFAULT_SAMPLE_GAP_MS,
                SAMPLE_GAP_MS,
            )?),
            carries: tumult_core::tool_policy::carries_server_value(args),
        })
    }
}

/// The value of `key`, when it is given and not `null`.
fn given<'a>(args: &'a NativeArgs, key: &str) -> Option<&'a serde_json::Value> {
    args.get(key).filter(|value| !value.is_null())
}

/// The text of `key`.
pub(crate) fn text(args: &NativeArgs, key: &str) -> Result<Option<String>, NativeError> {
    match given(args, key) {
        None => Ok(None),
        Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(NativeError::invalid_argument(key, "expected text")),
    }
}

/// The whole number of `key` within `bounds`: `default` when not given.
/// A value outside them is refused, not cut.
fn whole(
    args: &NativeArgs,
    key: &str,
    default: u64,
    bounds: std::ops::RangeInclusive<u64>,
) -> Result<u64, NativeError> {
    let Some(value) = given(args, key) else {
        return Ok(default);
    };
    value
        .as_u64()
        .filter(|number| bounds.contains(number))
        .ok_or_else(|| {
            NativeError::invalid_argument(
                key,
                format!(
                    "expected a whole number from {} to {}",
                    bounds.start(),
                    bounds.end()
                ),
            )
        })
}

fn flag(args: &NativeArgs, key: &str) -> Result<bool, NativeError> {
    match given(args, key) {
        None => Ok(false),
        Some(serde_json::Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(NativeError::invalid_argument(key, "expected true or false")),
    }
}

/// The seconds of `key` as a duration: `default` when not given. A value
/// that is not more than 0, is less than `min` or is more than `max` is
/// refused, not raised or cut.
fn seconds(
    args: &NativeArgs,
    key: &str,
    default: Duration,
    min: Option<Duration>,
    max: Duration,
) -> Result<Duration, NativeError> {
    let Some(value) = given(args, key) else {
        return Ok(default);
    };
    let low = min.map_or_else(
        || "more than 0".to_string(),
        |min| format!("at least {}", min.as_secs_f64()),
    );
    let bound = || {
        NativeError::invalid_argument(
            key,
            format!(
                "expected a number of seconds {low} and at most {}",
                max.as_secs()
            ),
        )
    };
    let seconds = value.as_f64().ok_or_else(bound)?;
    let duration = Duration::try_from_secs_f64(seconds).map_err(|_| bound())?;
    if duration.is_zero() || duration > max || min.is_some_and(|min| duration < min) {
        return Err(bound());
    }
    Ok(duration)
}

fn method(args: &NativeArgs) -> Result<Option<Method>, NativeError> {
    let Some(name) = text(args, "method")? else {
        return Ok(None);
    };
    let method = match name.to_ascii_uppercase().as_str() {
        "GET" => Method::GET,
        "HEAD" => Method::HEAD,
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "PATCH" => Method::PATCH,
        "DELETE" => Method::DELETE,
        "OPTIONS" => Method::OPTIONS,
        _ => {
            return Err(NativeError::invalid_argument(
                "method",
                "expected GET, HEAD, POST, PUT, PATCH, DELETE or OPTIONS",
            ))
        }
    };
    Ok(Some(method))
}

fn body(args: &NativeArgs) -> Result<Option<Body>, NativeError> {
    let text = text(args, "body")?;
    let json = given(args, "json").cloned();
    match (text, json) {
        (Some(_), Some(_)) => Err(NativeError::invalid_argument(
            "json",
            "give body or json, not both",
        )),
        (Some(text), None) => Ok(Some(Body::Text(text))),
        (None, Some(json)) => Ok(Some(Body::Json(json))),
        (None, None) => Ok(None),
    }
}

/// The request headers. A JSON body gets `content-type: application/json`
/// unless the step names one.
fn headers(args: &NativeArgs, body: Option<&Body>) -> Result<HeaderMap, NativeError> {
    let refused = || {
        NativeError::invalid_argument(
            "headers",
            "expected an object of header names and text values that HTTP allows",
        )
    };
    let mut map = HeaderMap::new();
    if let Some(given) = given(args, "headers") {
        let object = given.as_object().ok_or_else(refused)?;
        for (name, value) in object {
            if tumult_core::tool_policy::is_a_client_header(name) {
                return Err(NativeError::invalid_argument(
                    "headers",
                    "a step may not set Host, Content-Length, Transfer-Encoding, Connection, \
                     Upgrade, TE, Trailer, Keep-Alive or a Proxy- header",
                ));
            }
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| refused())?;
            let value = value.as_str().ok_or_else(refused)?;
            let mut value = HeaderValue::from_str(value).map_err(|_| refused())?;
            value.set_sensitive(true);
            map.append(name, value);
        }
    }
    if matches!(body, Some(Body::Json(_))) && !map.contains_key(CONTENT_TYPE) {
        map.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    Ok(map)
}

fn response_headers(args: &NativeArgs) -> Result<Vec<HeaderName>, NativeError> {
    let refused =
        || NativeError::invalid_argument("response_headers", "expected a list of header names");
    let Some(given) = given(args, "response_headers") else {
        return Ok(Vec::new());
    };
    given
        .as_array()
        .ok_or_else(refused)?
        .iter()
        .map(|name| {
            let name = name.as_str().ok_or_else(refused)?;
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| refused())
        })
        .collect()
}
