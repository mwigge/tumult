//! The functions of `tumult-cloud` a service may call with the cloud
//! account of the service.
//!
//! On a service each function must be listed in `cloud` of the tool
//! policy as `<provider>/<function>`, such as `aws/ec2_stop_instance`. A
//! function that destroys what it reaches runs only when its entry ends in
//! `!`, such as `aws/ec2_terminate_instance!`. A function that starts a
//! stored template or experiment names the one it may start, such as
//! `aws/fis_start_experiment:EXT1a2b3c`. An entry of a function that
//! stops or ends an instance lets it reach every instance the account of
//! the service reaches. The CLI is not judged: the user calls a cloud with
//! an account of their own.

/// The native plugin that reaches the cloud account of the service.
pub const CLOUD_PLUGIN: &str = "tumult-cloud";

/// The clouds of `tumult-cloud`: each function name starts with one and
/// `_`.
const PROVIDERS: [&str; 3] = ["aws", "azure", "gcp"];

/// Every function of `tumult-cloud`. A test of the executor checks that
/// the plugin has exactly these.
pub const CLOUD_FUNCTIONS: [&str; 9] = [
    "aws_fis_start_experiment",
    "aws_fis_stop_experiment",
    "aws_fis_experiment_status",
    "aws_ec2_stop_instance",
    "aws_ec2_terminate_instance",
    "azure_chaos_start",
    "azure_chaos_cancel",
    "azure_chaos_status",
    "gcp_compute_stop_instance",
];

/// The functions of `tumult-cloud` that destroy what they reach: their
/// entry needs a `!`.
pub const CLOUD_DESTROYS: [&str; 1] = ["aws_ec2_terminate_instance"];

/// The functions of `tumult-cloud` that start a stored template or
/// experiment, which may do anything: each entry names the one it lets a
/// step start.
pub const CLOUD_STARTS: [&str; 2] = ["aws_fis_start_experiment", "azure_chaos_start"];

/// One entry of `cloud`: a function of `tumult-cloud`, and whether the
/// entry lets it destroy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudEntry {
    /// The function, as a step names it, such as `aws_ec2_stop_instance`.
    pub function: String,
    /// Whether the entry ends in `!`.
    pub destroys: bool,
    /// The one stored template or experiment the entry lets a function
    /// that starts one start.
    pub id: Option<String>,
}

impl CloudEntry {
    /// Parse one entry of `cloud`: `<provider>/<function>`, with a `!` at
    /// the end for a function that destroys, and only then.
    ///
    /// # Errors
    ///
    /// Returns the reason when the entry names no function of
    /// `tumult-cloud`, or has a `!` that its function does not need.
    pub fn parse(entry: &str) -> Result<Self, String> {
        let (name, destroys) = match entry.strip_suffix('!') {
            Some(name) => (name, true),
            None => (entry, false),
        };
        let (name, id) = match name.split_once(':') {
            Some((name, id)) => (name, Some(id)),
            None => (name, None),
        };
        let function = name
            .split_once('/')
            .filter(|(provider, _)| PROVIDERS.contains(provider))
            .map(|(provider, rest)| format!("{provider}_{rest}"))
            .filter(|function| CLOUD_FUNCTIONS.contains(&function.as_str()))
            .ok_or_else(|| {
                format!(
                    "the cloud entry `{entry}` names no function of tumult-cloud: write \
                     <provider>/<function>, such as aws/ec2_stop_instance"
                )
            })?;
        if destroys && !CLOUD_DESTROYS.contains(&function.as_str()) {
            return Err(format!(
                "the cloud entry `{entry}` ends in !, which only a function that destroys \
                 takes"
            ));
        }
        let starts = CLOUD_STARTS.contains(&function.as_str());
        match id {
            None if starts => Err(format!(
                "the cloud entry `{entry}` names a function that starts a stored template: \
                 add the one it may start, such as aws/fis_start_experiment:<template id> or \
                 azure/chaos_start:<subscription>/<resource group>/<experiment>"
            )),
            Some(id) if !starts || !is_an_id(&function, id) => Err(format!(
                "the cloud entry `{entry}` names an id that its function does not take: only \
                 a function that starts a stored template takes one, as one text of letters, \
                 digits, `.`, `_`, `-`, `(` and `)`, and for Azure three of them with `/`"
            )),
            id => Ok(Self {
                function,
                destroys,
                id: id.map(str::to_string),
            }),
        }
    }
}

/// Whether `id` is an id that `function` takes: an AWS template id, or the
/// subscription, the resource group and the experiment of Azure.
fn is_an_id(function: &str, id: &str) -> bool {
    let part = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'(' | b')'))
    };
    if function.starts_with("azure_") {
        let parts: Vec<&str> = id.split('/').collect();
        return parts.len() == 3 && parts.iter().all(|p| part(p));
    }
    part(id)
}

/// The stored template or experiment a step of `function` with
/// `arguments` starts, as a `cloud` entry names it.
fn started_id(
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Option<String> {
    let text = |name: &str| arguments.get(name).and_then(serde_json::Value::as_str);
    if function.starts_with("azure_") {
        return Some(format!(
            "{}/{}/{}",
            text("subscription")?,
            text("resource_group")?,
            text("experiment_id")?
        ));
    }
    text("experiment_template_id").map(str::to_string)
}

impl super::ToolPolicy {
    /// The verdict on a step of `tumult-cloud` that calls `function`. On a
    /// service it needs an entry of `cloud`, with a `!` for a function
    /// that destroys.
    pub(super) fn judge_cloud(
        &self,
        function: &str,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> super::Verdict {
        if self.seat != super::Seat::Service {
            return super::Verdict::Cleared { admin: None };
        }
        // A function that starts a stored template needs the entry of the
        // one the step starts.
        let started = CLOUD_STARTS
            .contains(&function)
            .then(|| started_id(function, arguments));
        let entry = self
            .file
            .cloud
            .iter()
            .filter_map(|entry| CloudEntry::parse(entry).ok())
            .filter(|entry| entry.function == function)
            .find(|entry| {
                started
                    .as_ref()
                    .is_none_or(|id| id.is_some() && *id == entry.id)
            });
        match entry {
            None => super::Verdict::Refused {
                rule: super::Rule::CloudNotListed {
                    function: function.to_string(),
                },
            },
            Some(entry) if CLOUD_DESTROYS.contains(&function) && !entry.destroys => {
                super::Verdict::Refused {
                    rule: super::Rule::CloudDestroys {
                        function: function.to_string(),
                    },
                }
            }
            Some(_) => super::Verdict::Cleared { admin: None },
        }
    }
}
