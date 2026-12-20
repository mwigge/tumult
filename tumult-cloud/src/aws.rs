//! AWS connectors: Fault Injection Service (FIS) and a couple of direct,
//! high-signal EC2 faults.
//!
//! Requests are signed with `SigV4` ([`crate::sigv4`]) and sent with a plain
//! `reqwest` client — no `aws-sdk-*` dependency. Endpoints resolve from the
//! region by default; [`FisClient::with_endpoint`] / [`Ec2Client::with_endpoint`]
//! override the base URL for VPC interface endpoints and for the hermetic
//! mocked-HTTP tests.

use chrono::Utc;
use serde::Deserialize;

use crate::creds::AwsCredentials;
use crate::error::CloudError;
use crate::parts::{checked, path, IdKind, Part};
use crate::sigv4::{encode_query_value, sign, SignRequest};

/// EC2 Query-protocol API version.
const EC2_API_VERSION: &str = "2016-11-15";

/// Build a `reqwest::Method` from an uppercase verb, defaulting to `GET`.
fn method(verb: &str) -> reqwest::Method {
    match verb {
        "POST" => reqwest::Method::POST,
        "DELETE" => reqwest::Method::DELETE,
        _ => reqwest::Method::GET,
    }
}

/// Host authority (`host` or `host:port`) as `reqwest` will send it — the port
/// is included only when explicitly present (non-default), matching the mock
/// server and real service alike.
fn authority(url: &reqwest::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        (None, _) => String::new(),
    }
}

/// A `SigV4`-signing HTTP sender bound to one endpoint, region, and set of
/// credentials. Shared by [`FisClient`] and [`Ec2Client`].
struct Signer {
    http: reqwest::Client,
    endpoint: String,
    region: String,
    creds: AwsCredentials,
}

impl Signer {
    fn new(endpoint: String, region: String, creds: AwsCredentials) -> Self {
        Self {
            http: crate::http::client(),
            endpoint,
            region,
            creds,
        }
    }

    /// Sign and send one request, returning the response body text on 2xx or a
    /// typed [`CloudError`] otherwise. A query on `path` must be in the form
    /// `SigV4` signs: sorted by key, every key and value encoded.
    async fn send(
        &self,
        service: &str,
        verb: &str,
        path: &str,
        body: Vec<u8>,
        content_type: Option<&str>,
    ) -> Result<String, CloudError> {
        let url_str = format!("{}{path}", self.endpoint);
        let url = reqwest::Url::parse(&url_str).map_err(|e| CloudError::InvalidConfig {
            field: "endpoint",
            reason: e.to_string(),
        })?;
        let host = authority(&url);

        let extra: Vec<(String, String)> = content_type
            .map(|ct| vec![("content-type".to_string(), ct.to_string())])
            .unwrap_or_default();

        let signed = sign(
            &SignRequest {
                method: verb,
                host: &host,
                // The query is signed on its own, below.
                path: path.split_once('?').map_or(path, |(path, _)| path),
                query: url.query().unwrap_or_default(),
                body: &body,
                service,
                region: &self.region,
                extra_headers: &extra,
            },
            &self.creds,
            Utc::now(),
        );

        let mut request = self.http.request(method(verb), url);
        if let Some(ct) = content_type {
            request = request.header("content-type", ct);
        }
        for (name, value) in signed {
            request = request.header(name, value);
        }
        if !body.is_empty() {
            request = request.body(body);
        }

        let response = request
            .send()
            .await
            .map_err(|e| CloudError::Transport(e.to_string()))?;
        let status = response.status().as_u16();
        let text = response
            .text()
            .await
            .map_err(|e| CloudError::Transport(e.to_string()))?;
        if (200..300).contains(&status) {
            Ok(text)
        } else {
            Err(CloudError::from_status("aws", status, &text))
        }
    }
}

// ── FIS ────────────────────────────────────────────────────────

/// A summary of an FIS experiment's state, parsed from the API response.
#[derive(Debug, Deserialize)]
struct FisExperiment {
    id: String,
    #[serde(default)]
    state: FisState,
}

/// The `state` object of an FIS experiment.
#[derive(Debug, Default, Deserialize)]
struct FisState {
    #[serde(default)]
    status: String,
    #[serde(default)]
    reason: Option<String>,
}

/// The `{ "experiment": { … } }` envelope returned by FIS operations.
#[derive(Debug, Deserialize)]
struct FisEnvelope {
    experiment: FisExperiment,
}

/// Most pages of a `ListExperiments` answer that are read.
const MAX_LIST_PAGES: usize = 20;

/// The experiments asked for in one page: the most FIS gives.
const LIST_PAGE_SIZE: &str = "100";

/// One experiment as `ListExperiments` shows it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedExperiment {
    /// The experiment id.
    pub id: String,
    /// The template the experiment was started from.
    pub experiment_template_id: String,
    /// Where the experiment is in its life.
    pub state: ListedState,
    /// When the experiment was made, in seconds since the epoch.
    pub creation_time: f64,
}

/// The `state` of a listed experiment.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ListedState {
    /// `pending`, `initiating`, `running`, `completed`, `stopping`,
    /// `stopped`, `failed` or `cancelled`.
    pub status: String,
}

/// One page of a `ListExperiments` answer.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedPage {
    #[serde(default)]
    experiments: Vec<ListedExperiment>,
    #[serde(default)]
    next_token: Option<String>,
}

/// The path of the FIS experiment `experiment_id`.
fn experiment_path(experiment_id: &str) -> Result<String, CloudError> {
    path(&[
        Part::Fixed("experiments"),
        Part::Given("experiment_id", IdKind::FisExperiment, experiment_id),
    ])
}

/// The path and query of one `ListExperiments` page. The query is in the
/// form `SigV4` signs: sorted by key, every key and value encoded.
fn list_path(template_id: &str, next_token: Option<&str>) -> String {
    let mut pairs = vec![
        ("experimentTemplateId", template_id),
        ("maxResults", LIST_PAGE_SIZE),
    ];
    if let Some(token) = next_token {
        pairs.push(("nextToken", token));
    }
    pairs.sort_by_key(|(key, _)| *key);
    let query: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{}={}", encode_query_value(key), encode_query_value(value)))
        .collect();
    format!("/experiments?{}", query.join("&"))
}

/// A `ListExperiments` answer that cannot be used, as an error.
fn unusable_list(reason: &str) -> CloudError {
    CloudError::Api {
        provider: "aws",
        status: 200,
        message: format!("ListExperiments {reason}"),
    }
}

/// Render a parsed FIS response into a stable, human- and machine-friendly
/// one-line summary.
fn summarize_fis(verb: &str, text: &str) -> String {
    match serde_json::from_str::<FisEnvelope>(text) {
        Ok(env) => {
            let reason = env
                .experiment
                .state
                .reason
                .filter(|r| !r.is_empty())
                .map(|r| format!(", reason: {r}"))
                .unwrap_or_default();
            format!(
                "{verb} FIS experiment {} (status: {}{reason})",
                env.experiment.id, env.experiment.state.status
            )
        }
        Err(_) => format!("{verb} FIS experiment: {text}"),
    }
}

/// The id in an FIS response, when the response is an experiment.
fn fis_id(text: &str) -> Option<String> {
    serde_json::from_str::<FisEnvelope>(text)
        .ok()
        .map(|envelope| envelope.experiment.id)
}

/// What a start call gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedExperiment {
    /// The id FIS gave the new experiment. `None` when the answer was not
    /// an experiment.
    pub id: Option<String>,
    /// The one-line summary that goes into the journal.
    pub summary: String,
}

/// Connector for the AWS Fault Injection Service control plane.
pub struct FisClient {
    signer: Signer,
}

impl FisClient {
    /// Build a client whose endpoint is derived from `region`
    /// (`https://fis.<region>.amazonaws.com`).
    #[must_use]
    pub fn new(region: String, creds: AwsCredentials) -> Self {
        let endpoint = format!("https://fis.{region}.amazonaws.com");
        Self {
            signer: Signer::new(endpoint, region, creds),
        }
    }

    /// Build a client against an explicit `endpoint` base URL (VPC interface
    /// endpoint, or a mock server in tests).
    #[must_use]
    pub fn with_endpoint(endpoint: String, region: String, creds: AwsCredentials) -> Self {
        Self {
            signer: Signer::new(endpoint, region, creds),
        }
    }

    /// Start an experiment from a template (`StartExperiment`,
    /// `POST /experiments`).
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response (auth / not-found / throttled / generic API error).
    pub async fn start_experiment(&self, template_id: &str) -> Result<String, CloudError> {
        self.start(template_id).await.map(|started| started.summary)
    }

    /// Start an experiment from a template, and give back the id FIS gave it
    /// with the summary.
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response (auth / not-found / throttled / generic API error).
    pub async fn start(&self, template_id: &str) -> Result<StartedExperiment, CloudError> {
        // Idempotency token — unique per invocation, no `uuid` dependency.
        let client_token = format!(
            "tumult-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        );
        let template_id = checked("experiment_template_id", IdKind::FisTemplate, template_id)?;
        let body = serde_json::json!({
            "clientToken": client_token,
            "experimentTemplateId": template_id,
        });
        let payload = serde_json::to_vec(&body).map_err(|e| CloudError::InvalidConfig {
            field: "experiment_template_id",
            reason: e.to_string(),
        })?;
        let text = self
            .signer
            .send(
                "fis",
                "POST",
                "/experiments",
                payload,
                Some("application/json"),
            )
            .await?;
        Ok(StartedExperiment {
            id: fis_id(&text),
            summary: summarize_fis("started", &text),
        })
    }

    /// Stop a running experiment (`StopExperiment`,
    /// `DELETE /experiments/{id}`).
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response.
    pub async fn stop_experiment(&self, experiment_id: &str) -> Result<String, CloudError> {
        let path = experiment_path(experiment_id)?;
        let text = self
            .signer
            .send("fis", "DELETE", &path, Vec::new(), None)
            .await?;
        Ok(summarize_fis("stopped", &text))
    }

    /// Get an experiment's current state (`GetExperiment`,
    /// `GET /experiments/{id}`).
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response.
    pub async fn experiment_status(&self, experiment_id: &str) -> Result<String, CloudError> {
        let path = experiment_path(experiment_id)?;
        let text = self
            .signer
            .send("fis", "GET", &path, Vec::new(), None)
            .await?;
        Ok(summarize_fis("status of", &text))
    }

    /// The experiments of a template, in any state (`ListExperiments`,
    /// `GET /experiments?experimentTemplateId={id}&maxResults=100`), following
    /// `nextToken` for at most `MAX_LIST_PAGES` pages. An experiment the
    /// answer gives
    /// for another template is left out.
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response, and [`CloudError::Api`] when an answer is not in the shape
    /// read here or the pages do not end within the bound.
    pub async fn list_experiments(
        &self,
        template_id: &str,
    ) -> Result<Vec<ListedExperiment>, CloudError> {
        checked("experiment_template_id", IdKind::FisTemplate, template_id)?;
        let mut experiments = Vec::new();
        let mut next_token: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let path = list_path(template_id, next_token.as_deref());
            let text = self
                .signer
                .send("fis", "GET", &path, Vec::new(), None)
                .await?;
            let page: ListedPage = serde_json::from_str(&text)
                .map_err(|e| unusable_list(&format!("answer could not be read ({e}): {text}")))?;
            experiments.extend(
                page.experiments
                    .into_iter()
                    .filter(|experiment| experiment.experiment_template_id == template_id),
            );
            let Some(token) = page.next_token.filter(|token| !token.is_empty()) else {
                return Ok(experiments);
            };
            next_token = Some(token);
        }
        Err(unusable_list(&format!(
            "gave more than {MAX_LIST_PAGES} pages for template {template_id}"
        )))
    }
}

// ── EC2 (direct faults) ────────────────────────────────────────

/// Extract the text of the first `<tag>…</tag>` element, if present.
fn extract_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(&xml[start..end])
}

/// Connector for direct EC2 instance faults via the Query protocol.
pub struct Ec2Client {
    signer: Signer,
}

impl Ec2Client {
    /// Build a client whose endpoint is derived from `region`
    /// (`https://ec2.<region>.amazonaws.com`).
    #[must_use]
    pub fn new(region: String, creds: AwsCredentials) -> Self {
        let endpoint = format!("https://ec2.{region}.amazonaws.com");
        Self {
            signer: Signer::new(endpoint, region, creds),
        }
    }

    /// Build a client against an explicit `endpoint` base URL (mock server in
    /// tests).
    #[must_use]
    pub fn with_endpoint(endpoint: String, region: String, creds: AwsCredentials) -> Self {
        Self {
            signer: Signer::new(endpoint, region, creds),
        }
    }

    /// Stop an instance (`StopInstances`).
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response.
    pub async fn stop_instance(&self, instance_id: &str) -> Result<String, CloudError> {
        self.instance_action("StopInstances", instance_id).await
    }

    /// Terminate an instance (`TerminateInstances`). Irreversible.
    ///
    /// # Errors
    ///
    /// Returns a typed [`CloudError`] on transport failure or a non-2xx
    /// response.
    pub async fn terminate_instance(&self, instance_id: &str) -> Result<String, CloudError> {
        self.instance_action("TerminateInstances", instance_id)
            .await
    }

    /// Send a single-instance EC2 Query action against `POST /`.
    async fn instance_action(&self, action: &str, instance_id: &str) -> Result<String, CloudError> {
        // EC2 Query protocol: parameters go in the x-www-form-urlencoded body,
        // which is what gets signed as the payload.
        let instance_id = checked("instance_id", IdKind::Ec2Instance, instance_id)?;
        let body = format!(
            "Action={action}&Version={EC2_API_VERSION}&InstanceId.1={}",
            crate::sigv4::encode_query_value(instance_id)
        );
        let text = self
            .signer
            .send(
                "ec2",
                "POST",
                "/",
                body.into_bytes(),
                Some("application/x-www-form-urlencoded"),
            )
            .await?;
        let state = extract_tag(&text, "name").unwrap_or("accepted");
        Ok(format!("EC2 {action} on {instance_id}: {state}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authority_includes_explicit_port() {
        let url = reqwest::Url::parse("http://127.0.0.1:8080/x").unwrap();
        assert_eq!(authority(&url), "127.0.0.1:8080");
        let url = reqwest::Url::parse("https://fis.us-east-1.amazonaws.com/x").unwrap();
        assert_eq!(authority(&url), "fis.us-east-1.amazonaws.com");
    }

    #[test]
    fn extract_tag_pulls_first_element() {
        let xml = "<a><currentState><code>64</code><name>stopping</name></currentState></a>";
        assert_eq!(extract_tag(xml, "name"), Some("stopping"));
        assert_eq!(extract_tag(xml, "missing"), None);
    }

    #[test]
    fn summarize_fis_parses_envelope() {
        let text = r#"{"experiment":{"id":"EXPabc","state":{"status":"running"}}}"#;
        let summary = summarize_fis("started", text);
        assert!(summary.contains("EXPabc"));
        assert!(summary.contains("running"));
    }

    #[test]
    fn summarize_fis_falls_back_on_unexpected_body() {
        assert!(summarize_fis("started", "not json").contains("not json"));
    }
}
