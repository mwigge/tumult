//! Each value a step gives for a part of the path of a cloud call either
//! is refused before a request is sent, or reaches a local stand-in server
//! as exactly that one part: the verb, the host and the shape of the path
//! stay those of the function. The values are drawn from a fixed seed, so
//! a failure repeats.

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::Router;

use tumult_cloud::aws::{Ec2Client, FisClient};
use tumult_cloud::azure::ChaosClient;
use tumult_cloud::creds::AwsCredentials;
use tumult_cloud::error::CloudError;
use tumult_cloud::gcp::ComputeClient;

/// One request the stand-in server got.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    query: String,
    host: String,
}

type Log = Arc<Mutex<Vec<Seen>>>;

async fn record(
    State(log): State<Log>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> impl IntoResponse {
    log.lock().unwrap().push(Seen {
        method: method.to_string(),
        path: uri.path().to_string(),
        query: uri.query().unwrap_or_default().to_string(),
        host: headers
            .get("host")
            .and_then(|host| host.to_str().ok())
            .unwrap_or_default()
            .to_string(),
    });
    (StatusCode::OK, r#"{"experiments":[]}"#)
}

/// A stand-in server on a free port of this machine, and what it saw.
async fn stand_in() -> (String, String, Log) {
    let log: Log = Arc::default();
    let app = Router::new().fallback(record).with_state(Arc::clone(&log));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{address}"), address.to_string(), log)
}

fn creds() -> AwsCredentials {
    AwsCredentials {
        access_key_id: "AKIDEXAMPLE".to_string(),
        secret_access_key: "secret".to_string().into(),
        session_token: None,
    }
}

/// A small generator of the same values on every run.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A text of up to 12 characters, mostly of the characters that change
    /// a URL, with some of the ones an id takes.
    fn text(&mut self) -> String {
        const CHARS: &[char] = &[
            '.', '/', '?', '#', '%', '&', '=', ':', '@', ' ', '\\', '\n', '~', '+', ';', '!', '[',
            ']', 'é', '2', 'e', 'F', 'a', 'z', '0', '9', '-', '_', '(', ')',
        ];
        let len = usize::try_from(self.next() % 13).unwrap();
        (0..len)
            .map(|_| CHARS[usize::try_from(self.next()).unwrap() % CHARS.len()])
            .collect()
    }
}

/// The values every part gets: the ones that change a URL most often, and
/// a fixed number of drawn ones.
fn values() -> Vec<String> {
    let mut values: Vec<String> = [
        "",
        ".",
        "..",
        "../x",
        "a/b",
        "a?b",
        "a#b",
        "%2e%2e",
        "a%2Fb",
        "a b",
        "x\ny",
        "EXP1/../../x",
        "..%2F",
        "./.",
        "a\\b",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15);
    values.extend((0..150).map(|_| draw.text()));
    values
}

/// What a call must send: its verb, and its path as fixed parts and the
/// one part the value fills (`None`).
struct Shape {
    verb: &'static str,
    path: Vec<Option<&'static str>>,
    query: &'static str,
}

/// `path` with each `%` escape read as its byte, as a server reads it.
fn percent_decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%' && at + 2 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[at + 1..at + 3]).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escaped {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn a_percent_escape_is_read_as_its_byte() {
    assert_eq!(percent_decoded("/a%2Fb/%C3%A9"), "/a/b/é");
    assert_eq!(percent_decoded("/a%2"), "/a%2");
    assert_eq!(percent_decoded("/a%zz"), "/a%zz");
}

/// Whether the requests `seen` of a call with `value` keep to `shape`: one
/// request, to `host`, with the verb, the fixed parts, `value` as its one
/// part and the query of the shape. A refused call sends nothing.
fn holds(
    result: &Result<String, CloudError>,
    seen: &[Seen],
    host: &str,
    shape: &Shape,
    value: &str,
) -> Result<(), String> {
    if let Err(CloudError::InvalidConfig { .. }) = result {
        return if seen.is_empty() {
            Ok(())
        } else {
            Err(format!("refused, yet sent {seen:?}"))
        };
    }
    let [request] = seen else {
        return Err(format!("sent {seen:?}"));
    };
    // The path as the server reads it, after the `%` escapes: a `%2F` in a
    // value would be one more part here.
    let decoded = percent_decoded(&request.path);
    let parts: Vec<&str> = decoded.trim_start_matches('/').split('/').collect();
    let raw_parts = request.path.trim_start_matches('/').split('/').count();
    let fits = parts.len() == shape.path.len()
        && raw_parts == shape.path.len()
        && parts
            .iter()
            .zip(&shape.path)
            .all(|(part, fixed)| fixed.map_or(*part == value, |fixed| *part == fixed));
    if request.method != shape.verb || request.host != host || !fits {
        return Err(format!("sent {request:?}"));
    }
    if request.query != shape.query {
        return Err(format!("sent the query {}", request.query));
    }
    Ok(())
}

#[tokio::test]
async fn a_value_in_a_part_of_a_cloud_path_is_refused_or_stays_that_one_part() {
    let (base, host, log) = stand_in().await;
    let fis = FisClient::with_endpoint(base.clone(), "us-east-1".into(), creds());
    let azure = ChaosClient::with_endpoint(base.clone(), "token".to_string());
    let gcp = ComputeClient::with_endpoint(base.clone(), "token".to_string());
    let sub = "00000000-0000-0000-0000-000000000000";
    let api = "api-version=2024-01-01";
    let mut broken = Vec::new();
    for value in values() {
        let v = value.as_str();
        let experiment = |tail: Option<&'static str>| {
            let mut path = vec![Some("experiments"), None];
            path.extend(tail.map(Some));
            path
        };
        let arm = |at: usize, tail: Option<&'static str>| {
            let mut path = vec![
                Some("subscriptions"),
                Some(sub),
                Some("resourceGroups"),
                Some("rg-chaos"),
                Some("providers"),
                Some("Microsoft.Chaos"),
                Some("experiments"),
                Some("exp-1"),
            ];
            path[[1, 3, 7][at]] = None;
            path.extend(tail.map(Some));
            path
        };
        let gce = |at: usize| {
            let mut path = vec![
                Some("compute"),
                Some("v1"),
                Some("projects"),
                Some("tumult-lab"),
                Some("zones"),
                Some("us-central1-a"),
                Some("instances"),
                Some("vm-1"),
                Some("stop"),
            ];
            path[[3, 5, 7][at]] = None;
            path
        };
        let azure_parts = |at: usize| {
            let mut parts = [sub, "rg-chaos", "exp-1"];
            parts[at] = v;
            parts
        };
        let gcp_parts = |at: usize| {
            let mut parts = ["tumult-lab", "us-central1-a", "vm-1"];
            parts[at] = v;
            parts
        };
        let mut calls: Vec<(String, Shape, Result<String, CloudError>)> = Vec::new();
        log.lock().unwrap().clear();
        let result = fis.stop_experiment(v).await;
        calls.push((
            "aws_fis_stop_experiment".into(),
            Shape {
                verb: "DELETE",
                path: experiment(None),
                query: "",
            },
            result,
        ));
        check(&mut broken, &log, &host, v, calls.pop().unwrap());
        let result = fis.experiment_status(v).await;
        check(
            &mut broken,
            &log,
            &host,
            v,
            (
                "aws_fis_experiment_status".into(),
                Shape {
                    verb: "GET",
                    path: experiment(None),
                    query: "",
                },
                result,
            ),
        );
        for (at, name) in ["subscription", "resource_group", "experiment_id"]
            .iter()
            .enumerate()
        {
            let [s, r, e] = azure_parts(at);
            for (verb, tail, query) in [
                ("POST", Some("start"), api),
                ("POST", Some("cancel"), api),
                ("GET", None, api),
            ] {
                let result = match (verb, tail) {
                    ("POST", Some("start")) => azure.start(s, r, e).await,
                    ("POST", _) => azure.cancel(s, r, e).await,
                    _ => azure.status(s, r, e).await,
                };
                check(
                    &mut broken,
                    &log,
                    &host,
                    v,
                    (
                        format!("azure {verb} {tail:?} {name}"),
                        Shape {
                            verb,
                            path: arm(at, tail),
                            query,
                        },
                        result,
                    ),
                );
            }
        }
        for (at, name) in ["project", "zone", "instance"].iter().enumerate() {
            let [p, z, i] = gcp_parts(at);
            let result = gcp.stop_instance(p, z, i).await;
            check(
                &mut broken,
                &log,
                &host,
                v,
                (
                    format!("gcp_compute_stop_instance {name}"),
                    Shape {
                        verb: "POST",
                        path: gce(at),
                        query: "",
                    },
                    result,
                ),
            );
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

/// Check one call against its shape, and clear what the server saw.
fn check(
    broken: &mut Vec<String>,
    log: &Log,
    host: &str,
    value: &str,
    (name, shape, result): (String, Shape, Result<String, CloudError>),
) {
    let seen = std::mem::take(&mut *log.lock().unwrap());
    if let Err(why) = holds(&result, &seen, host, &shape, value) {
        broken.push(format!("{name} with {value:?}: {why}"));
    }
}

#[tokio::test]
async fn the_ids_of_an_aws_call_outside_its_path_are_checked_before_a_request() {
    let (base, _, log) = stand_in().await;
    let fis = FisClient::with_endpoint(base.clone(), "us-east-1".into(), creds());
    let ec2 = Ec2Client::with_endpoint(base, "us-east-1".into(), creds());
    for value in ["", "EXT1/../x", "EXT1&maxResults=1", "EXT1\"}"] {
        let started = fis.start_experiment(value).await;
        let listed = fis.list_experiments(value).await.map(|_| String::new());
        let stopped = ec2.stop_instance(value).await;
        let ended = ec2.terminate_instance(value).await;
        for result in [started, listed, stopped, ended] {
            assert!(
                matches!(result, Err(CloudError::InvalidConfig { .. })),
                "{value:?}: {result:?}"
            );
        }
    }
    assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
}

#[test]
fn a_region_outside_the_form_of_aws_names_no_endpoint() {
    for region in [
        "",
        "us-east-1.evil.test",
        "us-east-1/x",
        "localhost:1",
        "US-EAST-1",
        "x",
    ] {
        let lookup = |_: &str| None;
        let resolved = tumult_cloud::creds::resolve_region(Some(region), lookup);
        if region.is_empty() {
            assert!(resolved.is_err(), "{resolved:?}");
            continue;
        }
        assert!(
            matches!(
                resolved,
                Err(CloudError::InvalidConfig {
                    field: "region",
                    ..
                })
            ),
            "{region}: {resolved:?}"
        );
        let from_env = tumult_cloud::creds::resolve_region(None, |_| Some(region.to_string()));
        assert!(
            matches!(
                from_env,
                Err(CloudError::InvalidConfig {
                    field: "region",
                    ..
                })
            ),
            "{region}: {from_env:?}"
        );
    }
    for region in [
        "us-east-1",
        "eu-north-1",
        "us-gov-west-1",
        "ap-southeast-2",
        "cn-north-1",
    ] {
        assert_eq!(
            tumult_cloud::creds::resolve_region(Some(region), |_| None).unwrap(),
            region
        );
    }
}
