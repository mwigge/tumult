//! The functions of `tumult-cloud` a service may call with the cloud
//! account of the service.
//!
//! On a service each function must be listed in `cloud` of the tool
//! policy as `<provider>/<function>`, such as `aws/ec2_stop_instance`. A
//! function that destroys what it reaches runs only when its entry ends in
//! `!`, such as `aws/ec2_terminate_instance!`. The CLI is not judged: the
//! user calls a cloud with an account of their own.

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

/// One entry of `cloud`: a function of `tumult-cloud`, and whether the
/// entry lets it destroy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudEntry {
    /// The function, as a step names it, such as `aws_ec2_stop_instance`.
    pub function: String,
    /// Whether the entry ends in `!`.
    pub destroys: bool,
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
        Ok(Self { function, destroys })
    }
}

impl super::ToolPolicy {
    /// The verdict on a step of `tumult-cloud` that calls `function`. On a
    /// service it needs an entry of `cloud`, with a `!` for a function
    /// that destroys.
    pub(super) fn judge_cloud(&self, function: &str) -> super::Verdict {
        if self.seat != super::Seat::Service {
            return super::Verdict::Cleared { admin: None };
        }
        let entry = self
            .file
            .cloud
            .iter()
            .filter_map(|entry| CloudEntry::parse(entry).ok())
            .find(|entry| entry.function == function);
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
