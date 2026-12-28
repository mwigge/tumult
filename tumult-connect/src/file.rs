//! The file of the operator that names the tools Tumult connects to.
//!
//! `tumultd` and the CLI read the same file. It is judged as the tool policy
//! file is: a file that others may write is not taken, nor one with a field
//! that Tumult does not know. It names the file of each key, and never holds
//! a key.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use tumult_core::tool_policy::{read_policy_bytes, HttpRule, HttpRules, PolicyError, Seat};
use url::Url;

use crate::source::Feed;

/// The variable in which an operator names the connectors file.
pub const CONNECTORS_VARIABLE: &str = "TUMULT_CONNECTORS_FILE";

/// The name of the file in the `.tumult` folder of the home folder. Only the
/// CLI looks there.
const FILE_NAME: &str = "connectors.toml";

/// The longest name of a connector or of an environment.
const LONGEST_NAME: usize = 64;

/// The minutes between two reads, when the file does not say.
const EVERY_MINUTES: u32 = 5;

/// The longest uid of a data source of Grafana.
const LONGEST_UID: usize = 40;

/// The most minutes between two reads.
const MOST_MINUTES: u32 = 60;

/// The kind of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// `SigNoz`, in its cloud or on your own machines.
    Signoz,
    /// Grafana, your own or Grafana Cloud.
    Grafana,
    /// `PagerDuty`.
    PagerDuty,
    /// incident.io.
    #[serde(rename = "incident_io")]
    IncidentIo,
}

impl Kind {
    /// The name of the tool, for a person.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Signoz => "SigNoz",
            Self::Grafana => "Grafana",
            Self::PagerDuty => "PagerDuty",
            Self::IncidentIo => "incident.io",
        }
    }

    /// The least role that a key needs, for a person.
    #[must_use]
    pub const fn least_role(self) -> &'static str {
        match self {
            Self::Signoz => "signoz-viewer to read",
            Self::Grafana => {
                "Viewer to read, Editor to write back. With roles of your own, \
                 annotations:read and annotations:create are enough to write back"
            }
            Self::PagerDuty => {
                "a read-only API key. Tick Read-only API Key when you make it: it can then change \
                 nothing"
            }
            Self::IncidentIo => {
                "an API key with only the rights to view: viewer. Give it no right to create, \
                 edit or manage anything"
            }
        }
    }

    /// Whether Tumult only reads this kind of tool, and takes nothing from
    /// it but its incidents.
    const fn is_an_incident_tool(self) -> bool {
        matches!(self, Self::PagerDuty | Self::IncidentIo)
    }
}

/// Where and how Tumult tells a tool of its runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteBack {
    /// The address the runs go to: for `SigNoz` the one that takes OTLP over
    /// HTTP, without `/v1/traces`, and for Grafana its own.
    pub url: Url,
    /// The file that holds the key to send with, for a tool that asks for
    /// one.
    pub key_file: Option<PathBuf>,
    /// Krönika, as a browser reaches it, for the link to a run.
    pub kronika_url: Option<Url>,
}

/// One tool that Tumult connects to, as the operator wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    /// The name in commands and logs.
    pub name: String,
    /// The kind of tool.
    pub kind: Kind,
    /// Its address: the only host and port a request goes to.
    pub url: Url,
    /// The tool as a browser reaches it, for links: `url` when the file does
    /// not say.
    pub browser_url: Url,
    /// The operator says that the address is a private one.
    pub private_address: bool,
    /// The environment that its facts belong to.
    pub environment: String,
    /// The file that holds the key.
    pub key_file: PathBuf,
    /// What Tumult reads.
    pub read: Vec<Feed>,
    /// The uid of the data source of Grafana that holds the metrics. `None`
    /// takes the one that Grafana itself uses.
    pub metrics_source: Option<String>,
    /// How long Tumult waits after a read before the next one.
    pub every: Duration,
    /// Where Tumult tells the tool of its runs. `None`, when the file does
    /// not turn it on, sends nothing.
    pub write_back: Option<WriteBack>,
}

impl Connector {
    /// The tool as a browser reaches it, when the file says so apart from
    /// `url`: the address of an API has no page for a person.
    pub(crate) fn pages_of_the_tool(&self) -> Option<Url> {
        (self.browser_url != self.url).then(|| self.browser_url.clone())
    }
}

/// The tools of one operator file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connectors {
    path: PathBuf,
    all: Vec<Connector>,
}

/// Why a connectors file was not taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    /// There is no file at the path.
    #[error(
        "there is no connectors file at {}. Make one, or name yours in {CONNECTORS_VARIABLE}. The \
         page \"Connect Tumult to your tools\" of the docs has an example",
        .0.display()
    )]
    Missing(PathBuf),
    /// Its owner, its mode or a folder on the way to it breaks a rule.
    #[error(
        "the connectors file was not taken: {reason} ({}). It and each folder above it must belong \
         to root or to the user that runs Tumult, and nobody else may write them",
        .path.display()
    )]
    NotTaken { path: PathBuf, reason: String },
    /// Its text is not valid.
    #[error("the connectors file {} is not valid: {reason}", .path.display())]
    NotValid { path: PathBuf, reason: String },
    /// It has no connector with this name.
    #[error("{0}")]
    NoSuchConnector(String),
}

/// The file that `flag` or [`CONNECTORS_VARIABLE`] names. The flag wins.
#[must_use]
pub fn named_file(flag: Option<PathBuf>) -> Option<PathBuf> {
    flag.or_else(|| std::env::var_os(CONNECTORS_VARIABLE).map(PathBuf::from))
        .filter(|path| !path.as_os_str().is_empty())
}

/// The file in the home folder of the user, for the CLI.
#[must_use]
pub fn home_file() -> Option<PathBuf> {
    tumult_core::store::default_folder().map(|folder| folder.join(FILE_NAME))
}

impl Connectors {
    /// The tools of the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns why the file was not taken. No word of its values is in it
    /// but the names of connectors.
    pub fn read(path: &Path) -> Result<Self, FileError> {
        let bytes = read_policy_bytes(path)
            .map_err(|error| not_taken(&error))?
            .ok_or_else(|| FileError::Missing(path.to_path_buf()))?;
        let all = std::str::from_utf8(&bytes)
            .map_err(|_| "it is not UTF-8 text".to_string())
            .and_then(parse)
            .map_err(|reason| FileError::NotValid {
                path: path.to_path_buf(),
                reason,
            })?;
        Ok(Self {
            path: path.to_path_buf(),
            all,
        })
    }

    /// Where the file was read.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The tools, in the order of the file.
    #[must_use]
    pub fn all(&self) -> &[Connector] {
        &self.all
    }

    /// The tool with the name `name`.
    ///
    /// # Errors
    ///
    /// Returns [`FileError::NoSuchConnector`], with the names there are.
    pub fn find(&self, name: &str) -> Result<&Connector, FileError> {
        if let Some(found) = self.all.iter().find(|connector| connector.name == name) {
            return Ok(found);
        }
        let names: Vec<&str> = self.all.iter().map(|c| c.name.as_str()).collect();
        let known = if names.is_empty() {
            "The file has no connector".to_string()
        } else {
            format!("The file has: {}", names.join(", "))
        };
        Err(FileError::NoSuchConnector(format!(
            "no connector has the name '{name}' in {}. {known}",
            self.path.display()
        )))
    }
}

/// The words of the tool policy for `error`, about this file.
fn not_taken(error: &PolicyError) -> FileError {
    FileError::NotTaken {
        path: error.path().to_path_buf(),
        reason: error.for_the_log().replace(
            "the tool policy file the operator names",
            "the connectors file",
        ),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenFile {
    #[serde(default)]
    connector: Vec<WrittenConnector>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenConnector {
    name: String,
    kind: Kind,
    url: String,
    browser_url: Option<String>,
    #[serde(default)]
    private_address: bool,
    environment: String,
    key_file: PathBuf,
    read: Vec<Feed>,
    every_minutes: Option<u32>,
    #[serde(default)]
    write_back: bool,
    otlp_url: Option<String>,
    otlp_key_file: Option<PathBuf>,
    write_key_file: Option<PathBuf>,
    metrics_source: Option<String>,
    kronika_url: Option<String>,
}

fn parse(text: &str) -> Result<Vec<Connector>, String> {
    let written: WrittenFile = toml::from_str(text).map_err(|error| told(&error, text))?;
    let mut all: Vec<Connector> = Vec::new();
    for (index, one) in written.connector.into_iter().enumerate() {
        if !is_a_name(&one.name) {
            return Err(format!(
                "connector {} has a name that is not valid. A name has at most {LONGEST_NAME} \
                 letters, digits, dots, - and _",
                index + 1
            ));
        }
        if all.iter().any(|other| other.name == one.name) {
            return Err(format!("two connectors have the name '{}'", one.name));
        }
        let name = one.name.clone();
        all.push(judged(one).map_err(|reason| format!("connector '{name}': {reason}"))?);
    }
    Ok(all)
}

/// What the TOML reader says of `text`, with the line and without a value of
/// the file: a person may have put a key where it does not belong.
fn told(error: &toml::de::Error, text: &str) -> String {
    let message = error.message().lines().next().unwrap_or_default();
    let says_a_value = ["invalid type", "invalid value", "unknown variant"]
        .iter()
        .any(|start| message.starts_with(start));
    let reason = match message.rsplit_once("expected ") {
        Some((_, expected)) if says_a_value => format!("a value is not {expected}"),
        _ => message.to_string(),
    };
    let Some(span) = error.span() else {
        return reason;
    };
    let line = text
        .bytes()
        .take(span.start)
        .filter(|byte| *byte == b'\n')
        .count()
        + 1;
    format!("line {line}: {reason}")
}

fn judged(written: WrittenConnector) -> Result<Connector, String> {
    let url = judged_address("url", &written.url, written.private_address)?;
    let browser_url = match &written.browser_url {
        Some(text) => judged_url("browser_url", text)?,
        None => url.clone(),
    };
    if !is_a_name(&written.environment) {
        return Err(format!(
            "environment is not valid. It has at most {LONGEST_NAME} letters, digits, dots, - and _"
        ));
    }
    is_a_full_path("key_file", &written.key_file)?;
    if written.read.is_empty() {
        return Err("read is empty. Name at least one thing to read, such as alerts".into());
    }
    let every = written.every_minutes.unwrap_or(EVERY_MINUTES);
    if !(1..=MOST_MINUTES).contains(&every) {
        return Err(format!(
            "every_minutes is not valid. Write a number from 1 to {MOST_MINUTES}"
        ));
    }
    gives_what_is_read(&written)?;
    is_for_its_kind(&written)?;
    if let Some(uid) = &written.metrics_source {
        if !is_a_uid(uid) {
            return Err(format!(
                "metrics_source is not valid. Write the uid of a data source: at most \
                 {LONGEST_UID} letters, digits, - and _. It stands at the end of the address of \
                 its page in Grafana"
            ));
        }
    }
    let write_back = write_back_of(&written, &url)?;
    Ok(Connector {
        name: written.name,
        kind: written.kind,
        url,
        browser_url,
        private_address: written.private_address,
        environment: written.environment,
        key_file: written.key_file,
        read: written.read,
        metrics_source: written.metrics_source,
        every: Duration::from_secs(u64::from(every) * 60),
        write_back,
    })
}

/// Refuse to read what this kind of tool does not have, and to write to one
/// that Tumult only reads.
fn gives_what_is_read(written: &WrittenConnector) -> Result<(), String> {
    let tool = written.kind.title();
    let incidents = written.read.contains(&Feed::Incidents);
    if !written.kind.is_an_incident_tool() {
        if incidents {
            return Err(format!(
                "Tumult reads no incidents from {tool}. Take incidents out of read"
            ));
        }
        return Ok(());
    }
    if written.read.iter().any(|feed| *feed != Feed::Incidents) {
        return Err(format!(
            "Tumult reads only incidents from {tool}. Write read = [\"incidents\"]"
        ));
    }
    if written.write_back {
        return Err(format!(
            "Tumult only reads from {tool} and sends nothing back. Take write_back out"
        ));
    }
    Ok(())
}

/// Refuse a field that only another kind of tool has.
fn is_for_its_kind(written: &WrittenConnector) -> Result<(), String> {
    let of_signoz = [
        ("otlp_url", written.otlp_url.is_some()),
        ("otlp_key_file", written.otlp_key_file.is_some()),
    ];
    let of_grafana = [
        ("metrics_source", written.metrics_source.is_some()),
        ("write_key_file", written.write_key_file.is_some()),
    ];
    let of_others = match written.kind {
        Kind::Signoz => of_grafana.to_vec(),
        Kind::Grafana => of_signoz.to_vec(),
        Kind::PagerDuty | Kind::IncidentIo => {
            let link = [("kronika_url", written.kronika_url.is_some())];
            [&of_signoz[..], &of_grafana[..], &link[..]].concat()
        }
    };
    for (field, is_there) in of_others {
        if is_there {
            return Err(format!(
                "{field} is not for {}. Take it out",
                written.kind.title()
            ));
        }
    }
    Ok(())
}

/// Where to tell the tool at `url` of runs, when the entry turns that on. The other
/// fields for it are judged also when it is off, so that a wrong one is
/// found before it is needed.
fn write_back_of(written: &WrittenConnector, url: &Url) -> Result<Option<WriteBack>, String> {
    let address = |field, text: &Option<String>| {
        text.as_deref()
            .map(|text| judged_address(field, text, written.private_address))
            .transpose()
    };
    let otlp_url = address("otlp_url", &written.otlp_url)?;
    if let Some(file) = &written.otlp_key_file {
        is_a_full_path("otlp_key_file", file)?;
    }
    if let Some(file) = &written.write_key_file {
        is_a_full_path("write_key_file", file)?;
    }
    let kronika_url = written
        .kronika_url
        .as_deref()
        .map(|text| judged_url("kronika_url", text))
        .transpose()?;
    if !written.write_back {
        return Ok(None);
    }
    if written.kind == Kind::Grafana {
        let key_file = written.write_key_file.as_ref();
        return Ok(Some(WriteBack {
            url: url.clone(),
            key_file: Some(key_file.unwrap_or(&written.key_file).clone()),
            kronika_url,
        }));
    }
    let otlp_url = otlp_url.ok_or(
        "write_back is on, and otlp_url is not there. Write the address where the tool takes \
         OTLP over HTTP, such as http://signoz-ingester:4318",
    )?;
    Ok(Some(WriteBack {
        url: otlp_url,
        key_file: written.otlp_key_file.clone(),
        kronika_url,
    }))
}

fn is_a_full_path(field: &str, path: &Path) -> Result<(), String> {
    if path.is_absolute() {
        return Ok(());
    }
    Err(format!(
        "{field} must be the full path of a file that holds the key, such as \
         /etc/tumult/keys/signoz. It is not the place for the key itself"
    ))
}

/// The address `text` of `field` that a request goes to.
fn judged_address(field: &str, text: &str, private_address: bool) -> Result<Url, String> {
    let url = judged_url(field, text)?;
    if url.scheme() == "http" && !private_address {
        return Err(format!(
            "{field} starts with http, so others could read what is sent on its way. Use https. \
             For a server in your own network you may keep http and add private_address = true"
        ));
    }
    Ok(url)
}

/// The address `text` of `field`, judged by the rules an HTTP step has for
/// its URL. It has no query and no fragment: a key can stand there.
fn judged_url(field: &str, text: &str) -> Result<Url, String> {
    let url = HttpRules::new(&[], Seat::Cli)
        .judge_url(text, false)
        .map_err(|rule| match rule {
            HttpRule::MetadataAddress => format!(
                "{field} is a link-local or a cloud metadata address, and Tumult never sends \
                 anything there"
            ),
            _ => format!(
                "{field} is not valid. Write it as https://signoz.example.com, with a port when it \
                 has one, and with no user and no password"
            ),
        })?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(format!(
            "{field} may not have a part after ? or #. A key goes into a file of its own"
        ));
    }
    Ok(url)
}

/// Whether `text` is the uid of a data source of Grafana. It goes into the
/// path of a request, so it has no other character.
pub(crate) fn is_a_uid(text: &str) -> bool {
    (1..=LONGEST_UID).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

fn is_a_name(text: &str) -> bool {
    (1..=LONGEST_NAME).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}
