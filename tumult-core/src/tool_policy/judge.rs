//! The verdict on one provider.

use std::path::PathBuf;

use crate::types::{LoadTool, Provider};

use super::file::{expiry_date, remote_call, tool_call, AllowedStep};
use super::{Seat, ToolPolicy};

/// The native plugin whose one function runs a command on a remote host.
pub(super) const SSH_PLUGIN: &str = "tumult-ssh";

/// The function of [`SSH_PLUGIN`] that runs the command. Any other name is
/// not a function of the plugin, and the step fails without a connection.
pub(super) const SSH_FUNCTION: &str = "execute";

/// The function of [`SSH_PLUGIN`] that runs an action or a probe of a
/// bundled script plugin on the remote host. The judge takes the tool as
/// a bundled script, so the command needs no entry; the host does.
pub(super) const RUN_TOOL: &str = "run_tool";

/// The variables a control gets from Tumult at each event. They name the
/// event, so an entry does not hold them.
pub(super) const CONTROL_VARIABLES: [&str; 2] = ["TUMULT_CONTROL_EVENT", "TUMULT_CONTROL_ACTIVITY"];

/// The arguments a `script` or `native` control gets from Tumult at each
/// event; a script reads them as [`CONTROL_VARIABLES`].
pub(super) const CONTROL_ARGUMENTS: [&str; 2] = ["control_event", "control_activity"];

/// An image that a step starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub name: String,
    /// Whether it is the default of Tumult, which needs no entry.
    pub default: bool,
}

/// Where the executor finds a script plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSource {
    /// In the binary.
    Bundled,
    /// In this `allow_plugins` folder of the policy file, with the digest
    /// the policy lists.
    Admin(PathBuf),
}

/// What the judge needs to know of a step that only the executor can find
/// out: where it finds a script plugin and which images a step starts.
pub trait StepFacts {
    /// Where the executor finds the script plugin `plugin`, or `None` when
    /// it finds none.
    fn plugin_source(&self, plugin: &str) -> Option<PluginSource>;
    /// The images that `plugin::function` starts.
    fn images(&self, plugin: &str, function: &str) -> Vec<Image>;
    /// Whether the manifest of `plugin` marks `function` as one that runs
    /// on a service only when the operator lists it, such as a function
    /// that drops a database or loads the host of the service.
    fn listed_on_a_service(&self, _plugin: &str, _function: &str) -> bool {
        false
    }
    /// The argument whose value a `service_functions` entry of
    /// `plugin::function` names, when its manifest binds its entries to
    /// one. None by default.
    fn entry_names(&self, _plugin: &str, _function: &str) -> Option<String> {
        None
    }
    /// The arguments of `plugin::function` that name a target. None by
    /// default.
    fn targets(&self, _plugin: &str, _function: &str) -> Vec<super::TargetArgument> {
        Vec::new()
    }
    /// The first argument of a native step of `plugin::function` with
    /// `arguments` whose value is not of the form the function takes, or
    /// `None`. None by default.
    fn malformed_argument(
        &self,
        _plugin: &str,
        _function: &str,
        _arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Option<String> {
        None
    }
    /// The names of the arguments `plugin::function` declares. None by
    /// default.
    fn argument_names(&self, _plugin: &str, _function: &str) -> Vec<String> {
        Vec::new()
    }
    /// Whether `plugin::function` is a native function that reads only the
    /// arguments it declares, so a step that names another is refused.
    /// False by default.
    fn reads_only_declared(&self, _plugin: &str, _function: &str) -> bool {
        false
    }
}

/// The names `plugin::function` declares: its arguments and its targets.
fn declared_names(facts: &dyn StepFacts, plugin: &str, function: &str) -> Vec<String> {
    let mut names = facts.argument_names(plugin, function);
    names.extend(
        facts
            .targets(plugin, function)
            .into_iter()
            .flat_map(|target| {
                std::iter::once(target.name).chain(target.port.map(|port| port.name))
            }),
    );
    names
}

/// The first name of `arguments`, in order, that the native function
/// `plugin::function` does not declare, when it reads only those. The mark
/// a template puts on a step that carries a value of the server is no
/// argument of the step.
fn undeclared_name(
    facts: &dyn StepFacts,
    plugin: &str,
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Option<String> {
    if !facts.reads_only_declared(plugin, function) {
        return None;
    }
    let declared = declared_names(facts, plugin, function);
    let mut names: Vec<&String> = arguments.keys().collect();
    names.sort();
    names
        .into_iter()
        .find(|name| {
            name.as_str() != super::CARRIES_SERVER_VALUE && !declared.iter().any(|d| d == *name)
        })
        .cloned()
}

/// The rule the names of `arguments` break, with the names `declared`: a
/// name given twice in two cases, or a declared name in another case.
fn exact_names(
    arguments: &std::collections::HashMap<String, serde_json::Value>,
    declared: &[String],
) -> Option<Rule> {
    let mut names: Vec<&String> = arguments.keys().collect();
    names.sort();
    for (at, name) in names.iter().enumerate() {
        if names[at + 1..]
            .iter()
            .any(|other| other.eq_ignore_ascii_case(name))
        {
            return Some(Rule::ArgumentNameTwice {
                argument: (*name).clone(),
            });
        }
    }
    names.iter().find_map(|name| {
        if declared.iter().any(|known| known == *name) {
            return None;
        }
        declared
            .iter()
            .find(|known| known.eq_ignore_ascii_case(name))
            .map(|known| Rule::ArgumentNameCase {
                argument: known.clone(),
            })
    })
}

/// The rule that refuses a step. Its words name no value of the step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// A `process` step that no `allow_steps` entry names exactly.
    ProcessNotListed,
    /// The `allow_steps` entry of the step expired.
    EntryExpired { on: String },
    /// A script plugin that is neither bundled nor in an `allow_plugins`
    /// folder with its digest.
    PluginNotProvided,
    /// An SSH command that no `allow_remote` entry names exactly.
    RemoteNotListed,
    /// An SSH step of a service whose host, user and port no
    /// `allow_remote` entry names.
    RemoteHostNotListed,
    /// An image that is not a default of Tumult and not in `images`.
    ImageNotListed,
    /// A load tool that Tumult does not provide.
    LoadToolNotProvided,
    /// A step that sets a variable or an argument only Tumult sets.
    ControlVariableSet,
    /// A step that sets `PATH`, a variable the loader or a shell reads
    /// before the program runs, or a variable of a service of Tumult.
    StepVariableRefused,
    /// A step of a service that sets, in its env or by an argument of a
    /// script, a setting of the operator, a folder Tumult names for the
    /// run, or a name of a value of the configuration or the secrets.
    ServiceStepVariableRefused,
    /// An HTTP step whose request the host rules refuse.
    Http(super::HttpRule),
    /// A native step whose function or argument name holds a placeholder.
    NativeNameFilled,
    /// On a service, a function its manifest marks that no
    /// `service_functions` entry allows: `entry` is the form the step
    /// needs.
    FunctionNotListed {
        function: String,
        entry: super::ServiceEntry,
    },
    /// On a service, an argument that names a target no `targets` entry
    /// holds. It names the argument, never its value.
    TargetNotListed { argument: String },
    /// An argument that names a link-local or metadata address that no
    /// `targets` entry names exactly.
    TargetMetadata { argument: String },
    /// An argument that names a host or an address that is not written in
    /// its plain form. It names the argument, never its value.
    TargetNotAHost { argument: String },
    /// An argument that holds the port of a target and is not a port in
    /// its plain form: decimal digits of 1 to 65535, with no sign and no
    /// leading zero.
    TargetNotAPort { argument: String },
    /// On a service, a step that leaves out a target argument whose
    /// absence makes the function reach every address, under no
    /// `service_functions` entry `<function>:every-address`.
    TargetEveryAddress { argument: String, function: String },
    /// On a service, a step of `tumult-cloud` whose function no `cloud`
    /// entry lists.
    CloudNotListed { function: String },
    /// On a service, a step of `tumult-cloud` whose function destroys and
    /// whose `cloud` entry does not end in `!`.
    CloudDestroys { function: String },
    /// On a service, a step of `tumult-kubernetes` that names no namespace:
    /// it reaches the whole cluster.
    ClusterWide,
    /// On a service, a `noop` step whose text carries a value of the
    /// server.
    NoopServerValue,
    /// A Kubernetes network policy whose own namespace is not the one its
    /// step names.
    NetworkPolicyNamespace,
    /// A step whose function gives the Docker socket to a container, where
    /// the steps reach Docker another way.
    DockerSocketNeeded {
        /// The function, as `<plugin>/<function>`.
        function: String,
        /// How the steps reach Docker, such as `tcp`.
        over: String,
    },
    /// Such a step, where the steps reach Docker through a context of the
    /// Docker CLI that can not be read.
    DockerContextUnknown {
        /// The function, as `<plugin>/<function>`.
        function: String,
    },
    /// A step that names one argument twice, in two cases.
    ArgumentNameTwice {
        /// One of the two names.
        argument: String,
    },
    /// A step that names a declared argument in another case.
    ArgumentNameCase {
        /// The declared name.
        argument: String,
    },
    /// An argument whose value is not of the form its function takes for
    /// it, such as a cloud id that would become a part of the path of a
    /// call.
    ArgumentForm {
        /// The argument.
        argument: String,
        /// The function, as `<plugin>/<function>`.
        function: String,
    },
    /// A native step that names an argument its function does not
    /// declare: the function would never read it.
    ArgumentNotDeclared {
        /// The argument.
        argument: String,
        /// The function, as `<plugin>/<function>`.
        function: String,
    },
}

impl Rule {
    /// The name of the rule, for a program that reads a refusal. It stays
    /// the same when the text of the rule changes.
    #[must_use]
    pub fn id(&self) -> &'static str {
        match self {
            Self::ProcessNotListed => "tool.process_not_listed",
            Self::EntryExpired { .. } => "tool.entry_expired",
            Self::PluginNotProvided => "tool.plugin_not_provided",
            Self::RemoteNotListed => "tool.remote_not_listed",
            Self::RemoteHostNotListed => "tool.remote_host_not_listed",
            Self::ImageNotListed => "tool.image_not_listed",
            Self::LoadToolNotProvided => "tool.load_tool_not_provided",
            Self::ControlVariableSet => "tool.control_variable_set",
            Self::StepVariableRefused => "tool.step_variable_refused",
            Self::ServiceStepVariableRefused => "tool.service_step_variable_refused",
            Self::Http(_) => "tool.http",
            Self::NativeNameFilled => "tool.native_name_filled",
            Self::FunctionNotListed { .. } => "tool.function_not_listed",
            Self::TargetNotListed { .. } => "tool.target_not_listed",
            Self::TargetMetadata { .. } => "tool.target_metadata",
            Self::TargetNotAHost { .. } => "tool.target_not_a_host",
            Self::TargetNotAPort { .. } => "tool.target_not_a_port",
            Self::TargetEveryAddress { .. } => "tool.target_every_address",
            Self::CloudNotListed { .. } => "tool.cloud_not_listed",
            Self::CloudDestroys { .. } => "tool.cloud_destroys",
            Self::ClusterWide => "tool.cluster_wide",
            Self::NoopServerValue => "tool.noop_server_value",
            Self::NetworkPolicyNamespace => "tool.network_policy_namespace",
            Self::DockerSocketNeeded { .. } => "tool.docker_socket_needed",
            Self::DockerContextUnknown { .. } => "tool.docker_context_unknown",
            Self::ArgumentNameTwice { .. } => "tool.argument_name_twice",
            Self::ArgumentNameCase { .. } => "tool.argument_name_case",
            Self::ArgumentForm { .. } => "tool.argument_form",
            Self::ArgumentNotDeclared { .. } => "tool.argument_not_declared",
        }
    }
}

/// The native plugin that reaches the Kubernetes cluster of the service.
const KUBERNETES_PLUGIN: &str = "tumult-kubernetes";

/// The function of that plugin that applies a network policy, which may
/// name a namespace of its own.
const NETWORK_POLICY: &str = "apply_network_policy";

/// Whether the network policy of a step names no namespace of its own, or
/// the one the step names: the judge does not leave that to the cluster.
fn names_its_own_namespace(
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> bool {
    let inside = arguments
        .get("policy")
        .and_then(|policy| policy.get("metadata"))
        .and_then(|metadata| metadata.get("namespace"));
    match inside {
        None | Some(serde_json::Value::Null) => true,
        Some(namespace) => Some(namespace) == arguments.get("namespace"),
    }
}

/// The native plugin whose `noop` gives back a text.
const HOLD_PLUGIN: &str = "tumult-hold";

/// The bundled plugin whose `k6-start` step can export to an OTLP endpoint.
const LOAD_PLUGIN: &str = "tumult-loadtest";

/// The argument of that step that names the OTLP endpoint.
const OTEL_ENDPOINT: &str = "otel_endpoint";

/// The argument of that step that names the output of k6.
const K6_OUT: &str = "k6_out";

/// The output of k6 that sends to an address: `influxdb=<url>`.
const INFLUXDB: &str = "influxdb";

/// Where k6 sends the `influxdb` output that names no address.
const INFLUXDB_DEFAULT: &str = "http://localhost:8086";

impl std::fmt::Display for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProcessNotListed => f.write_str(
                "a process step runs only under an exact allow_steps entry of the tool policy",
            ),
            Self::EntryExpired { on } => {
                write!(
                    f,
                    "its allow_steps entry of the tool policy expired on {on}"
                )
            }
            Self::PluginNotProvided => f.write_str(
                "a script plugin runs only if it is bundled in the binary or in an \
                 allow_plugins folder of the tool policy with its digest",
            ),
            Self::RemoteNotListed => f.write_str(
                "an SSH command runs only under an exact allow_remote entry of the tool policy, \
                 with its user, its port, its key file and its host key policy",
            ),
            Self::RemoteHostNotListed => f.write_str(
                "on a service, an SSH step runs only under an allow_remote entry of the tool \
                 policy that names its host, its user and its port. An admin adds one with: \
                 tumult tools allow-step <experiment file> <activity name>",
            ),
            Self::ImageNotListed => f.write_str(
                "an image runs only if it is a default of Tumult or under images in the tool \
                 policy",
            ),
            Self::ControlVariableSet => f.write_str(
                "a step may not set TUMULT_CONTROL_EVENT or TUMULT_CONTROL_ACTIVITY, nor pass \
                 the arguments control_event or control_activity; only Tumult sets them, for a \
                 control",
            ),
            Self::StepVariableRefused => f.write_str(
                "a step may not set PATH, a variable the loader or a shell reads first (such as \
                 LD_PRELOAD, any LD_ or DYLD_ name, BASH_ENV, ENV, IFS or PYTHONPATH), a variable \
                 that changes how a shell, a runtime, a tool, TLS or a proxy behaves (such as \
                 HOME, NODE_OPTIONS, KUBECONFIG, any GIT_, SSH_ or DOCKER_ name, or HTTPS_PROXY), \
                 a K6_ or OTEL_ name, or a variable Tumult uses for its own secrets; an \
                 admin passes one of the others to every step with: tumult tools allow-step-env \
                 <NAME>",
            ),
            Self::ServiceStepVariableRefused => f.write_str(
                "a step of this server may not set a setting of the operator (such as \
                 TUMULT_K6_BINARY or TUMULT_PUMBA_IMAGE) in its env, nor TUMULT_RUN_DIR, \
                 TUMULT_FILES_DIR or a TUMULT_CONFIG_ or TUMULT_SECRET_ name in its env or as an \
                 argument of a script, also under an allow_steps entry; the operator sets them \
                 in the environment of the service",
            ),
            Self::LoadToolNotProvided => f.write_str(
                "a load runs only with a load tool that Tumult provides (k6 or oha); see the \
                 tool policy",
            ),
            Self::Http(rule) => rule.fmt(f),
            Self::NativeNameFilled => f.write_str(
                "a native step takes no placeholder in its function or in the name of an \
                 argument; only a value may be filled in",
            ),
            Self::FunctionNotListed { function, entry } => write!(
                f,
                "on a service, {function} runs only when the operator lists it in \
                 service_functions of the tool policy. The operator adds it with: tumult tools \
                 allow-function {}",
                entry.command(function)
            ),
            Self::TargetNotListed { argument } => write!(
                f,
                "on a service, the argument {argument} names a target only if the targets list \
                 of the tool policy holds it. An admin adds one with: tumult tools allow-target \
                 <target>"
            ),
            Self::TargetMetadata { argument } => write!(
                f,
                "the argument {argument} names a link-local or cloud metadata address, which a \
                 step reaches only under an exact entry of the targets list of the tool policy"
            ),
            Self::TargetNotAHost { argument } => write!(
                f,
                "the argument {argument} is not a host name or address in its plain form: four \
                 decimal parts, an IPv6 address, or a name whose last label is no number"
            ),
            Self::TargetNotAPort { argument } => write!(
                f,
                "the argument {argument} is not a port in its plain form: decimal digits of 1 \
                 to 65535, with no sign and no leading zero"
            ),
            Self::TargetEveryAddress { argument, function } => write!(
                f,
                "on a service, a step of {function} without the argument {argument} reaches \
                 every address: it runs only under the entry {function}:every-address of \
                 service_functions of the tool policy. The operator adds it with: tumult tools \
                 allow-function {function} --for every-address"
            ),
            Self::CloudNotListed { function } => write!(
                f,
                "on a service, the tumult-cloud function {function} runs only under an entry \
                 of the cloud list of the tool policy. An admin adds one with: tumult tools \
                 allow-cloud <provider>/<function>"
            ),
            Self::CloudDestroys { function } => write!(
                f,
                "on a service, the tumult-cloud function {function} destroys what it reaches: \
                 it runs only under a cloud entry that ends in !"
            ),
            Self::ClusterWide => f.write_str(
                "on a service, a step of tumult-kubernetes names a namespace of the targets \
                 list of the tool policy; a step of the whole cluster, such as one on a node, \
                 does not run there",
            ),
            Self::NetworkPolicyNamespace => f.write_str(
                "the network policy of the step names a namespace of its own that is not the \
                 namespace of the step; leave it out or name the same one",
            ),
            Self::DockerSocketNeeded { function, over } => write!(
                f,
                "the function {function} needs the Docker socket; this server reaches Docker \
                 over {over}. Run it on a machine where DOCKER_HOST is not set or names a unix:// \
                 socket"
            ),
            Self::DockerContextUnknown { function } => write!(
                f,
                "the function {function} needs the Docker socket, and the Docker context of the \
                 steps (DOCKER_CONTEXT, or the one of DOCKER_CONFIG) can not be judged. Set \
                 DOCKER_HOST to a unix:// socket and list it under step_env, or pass the folder \
                 that holds the context as DOCKER_CONFIG"
            ),
            Self::ArgumentNameTwice { argument } => write!(
                f,
                "the step names the argument `{argument}` twice, in two cases; the names of \
                 arguments are exact"
            ),
            Self::ArgumentNameCase { argument } => write!(
                f,
                "the step names the argument `{argument}` in another case; the names of \
                 arguments are exact"
            ),
            Self::ArgumentForm { argument, function } => write!(
                f,
                "the argument `{argument}` of {function} is not of the form its function takes; \
                 a cloud id is in the form its provider gives it"
            ),
            Self::ArgumentNotDeclared { argument, function } => write!(
                f,
                "{function} takes no argument `{argument}`; `tumult discover` lists the \
                 arguments it takes"
            ),
            Self::NoopServerValue => f.write_str(
                "on a service, the text of a noop step may not carry a secret or a \
                 configuration value of type env",
            ),
        }
    }
}

/// The entry of the admin that lets a step run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminEntry {
    /// The list of the policy file that holds the entry.
    pub list: &'static str,
    /// Who added it, when the entry says.
    pub added_by: Option<String>,
}

impl std::fmt::Display for AdminEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "an {} entry of the tool policy", self.list)?;
        match &self.added_by {
            Some(who) => write!(f, ", added by {who}"),
            None => Ok(()),
        }
    }
}

/// The verdict on one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The step may run: a tool Tumult provides, or under `admin`.
    Cleared { admin: Option<AdminEntry> },
    /// The step may not run.
    Refused { rule: Rule },
}

impl Verdict {
    const PROVIDED: Self = Self::Cleared { admin: None };

    fn refused(rule: Rule) -> Self {
        Self::Refused { rule }
    }

    fn admin(list: &'static str, added_by: Option<&String>) -> Self {
        Self::Cleared {
            admin: Some(AdminEntry {
                list,
                added_by: added_by.cloned(),
            }),
        }
    }
}

impl ToolPolicy {
    /// The verdict on `provider`, with what the executor knows of it in
    /// `facts`.
    #[must_use]
    pub fn judge(&self, provider: &Provider, facts: &dyn StepFacts) -> Verdict {
        self.judge_on(provider, facts, chrono::Utc::now().date_naive())
    }

    /// [`ToolPolicy::judge`] on the day `today`: an `allow_steps` entry
    /// that expired before it refuses its step.
    #[must_use]
    pub fn judge_on(
        &self,
        provider: &Provider,
        facts: &dyn StepFacts,
        today: chrono::NaiveDate,
    ) -> Verdict {
        // Only Tumult gives a control its event, apart from the step it
        // judges: a step that sets it is refused, with an entry or not.
        if sets_a_control_variable(provider) {
            return Verdict::refused(Rule::ControlVariableSet);
        }
        // The program of a step starts in a small environment: its own env
        // may not steer the loader, the shell or the PATH, with an entry or
        // not.
        if sets_a_refused_variable(provider) {
            return Verdict::refused(Rule::StepVariableRefused);
        }
        // On a service the settings of the operator and the names Tumult
        // gives a run are the operator's: an entry does not open them.
        if self.seat == super::Seat::Service && sets_a_setting_of_the_service(provider) {
            return Verdict::refused(Rule::ServiceStepVariableRefused);
        }
        // The judge and the tool read the same name: a name twice in two
        // cases, or a declared name in another case, is refused.
        if let Provider::Script {
            plugin,
            function,
            arguments,
            ..
        }
        | Provider::Native {
            plugin,
            function,
            arguments,
        } = provider
        {
            if let Some(rule) = exact_names(arguments, &declared_names(facts, plugin, function)) {
                return Verdict::refused(rule);
            }
        }
        match provider {
            Provider::Process {
                path,
                arguments,
                env,
                ..
            } => self.judge_process(path, arguments, env, today),
            Provider::Script {
                plugin,
                function,
                arguments,
                ..
            } => {
                // The entry of a marked function first: a caller without it
                // learns nothing of the other lists.
                let listed = self.judge_service_function(plugin, function, arguments, facts);
                let source = facts.plugin_source(plugin);
                let endpoint = if source == Some(PluginSource::Bundled) && plugin == LOAD_PLUGIN {
                    first_refusal(
                        self.judge_otel_endpoint(arguments),
                        self.judge_k6_output(arguments),
                    )
                } else {
                    Verdict::PROVIDED
                };
                let folder = self.judge_source(source);
                let images = self.judge_images(&facts.images(plugin, function));
                let targets = self.judge_targets(
                    &format!("{plugin}/{function}"),
                    &facts.targets(plugin, function),
                    arguments,
                );
                first_refusal(
                    listed,
                    first_refusal(
                        first_refusal(folder, endpoint),
                        first_refusal(images, targets),
                    ),
                )
            }
            Provider::Native {
                plugin,
                function,
                arguments,
            } => {
                if names_a_placeholder(function, arguments) {
                    return Verdict::refused(Rule::NativeNameFilled);
                }
                // On every seat: the function would never read the name.
                if let Some(argument) = undeclared_name(facts, plugin, function, arguments) {
                    return Verdict::refused(Rule::ArgumentNotDeclared {
                        argument,
                        function: format!("{plugin}/{function}"),
                    });
                }
                // On every seat: a value out of its form could change the
                // call the function makes.
                if let Some(argument) = facts.malformed_argument(plugin, function, arguments) {
                    return Verdict::refused(Rule::ArgumentForm {
                        argument,
                        function: format!("{plugin}/{function}"),
                    });
                }
                let listed = self.judge_service_function(plugin, function, arguments, facts);
                if matches!(listed, Verdict::Refused { .. }) {
                    return listed;
                }
                if plugin == super::CLOUD_PLUGIN {
                    let cloud = self.judge_cloud(function, arguments);
                    if matches!(cloud, Verdict::Refused { .. }) {
                        return cloud;
                    }
                }
                let targets_of = facts.targets(plugin, function);
                if plugin == KUBERNETES_PLUGIN
                    && function == NETWORK_POLICY
                    && !names_its_own_namespace(arguments)
                {
                    return Verdict::refused(Rule::NetworkPolicyNamespace);
                }
                if self.seat == Seat::Service {
                    let names_a_namespace = targets_of
                        .iter()
                        .any(|target| target.kind == super::TargetKind::Namespace);
                    if plugin == KUBERNETES_PLUGIN && !names_a_namespace {
                        return Verdict::refused(Rule::ClusterWide);
                    }
                    if plugin == HOLD_PLUGIN && super::carries_server_value(arguments) {
                        return Verdict::refused(Rule::NoopServerValue);
                    }
                }
                let remote = match (plugin.as_str(), function.as_str()) {
                    (SSH_PLUGIN, SSH_FUNCTION) => self.judge_remote(arguments),
                    (SSH_PLUGIN, RUN_TOOL) => self.judge_remote_tool(arguments, facts),
                    (plugin, _) if plugin == super::HTTP_PLUGIN => self.judge_http(arguments),
                    _ => Verdict::PROVIDED,
                };
                let images = self.judge_images(&facts.images(plugin, function));
                let targets =
                    self.judge_targets(&format!("{plugin}/{function}"), &targets_of, arguments);
                first_refusal(
                    listed,
                    first_refusal(first_refusal(remote, images), targets),
                )
            }
        }
    }

    /// The verdict on the load block: a load tool Tumult provides.
    #[must_use]
    pub fn judge_load(&self, tool: &LoadTool) -> Verdict {
        match tool {
            LoadTool::K6 | LoadTool::Oha => Verdict::PROVIDED,
            LoadTool::Jmeter => Verdict::refused(Rule::LoadToolNotProvided),
        }
    }

    fn judge_process(
        &self,
        path: &str,
        arguments: &[String],
        env: &std::collections::HashMap<String, String>,
        today: chrono::NaiveDate,
    ) -> Verdict {
        let env: std::collections::BTreeMap<&String, &String> = env.iter().collect();
        let names = |entry: &AllowedStep| {
            entry.program == path
                && entry.arguments == arguments
                && entry.env.len() == env.len()
                && entry.env.iter().all(|(k, v)| env.get(k) == Some(&v))
        };
        let Some(entry) = self.file.allow_steps.iter().find(|entry| names(entry)) else {
            return Verdict::refused(Rule::ProcessNotListed);
        };
        let expired = entry
            .expires
            .as_deref()
            .filter(|on| expiry_date(on).is_ok_and(|last| last < today));
        if let Some(on) = expired {
            return Verdict::refused(Rule::EntryExpired { on: on.to_string() });
        }
        Verdict::admin("allow_steps", entry.added_by.as_ref())
    }

    /// On a service, a function its manifest marks runs only under a
    /// `service_functions` entry that allows the step: the entry with the
    /// value of the argument its manifest binds, else
    /// `plugin/function:every-address` for a step that leaves out a target
    /// whose absence reaches every address, else the plain
    /// `plugin/function` or the wider `:every-address` one. The CLI runs it
    /// as the user who starts it.
    fn judge_service_function(
        &self,
        plugin: &str,
        function: &str,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
        facts: &dyn StepFacts,
    ) -> Verdict {
        if self.seat != Seat::Service || !facts.listed_on_a_service(plugin, function) {
            return Verdict::PROVIDED;
        }
        let named = format!("{plugin}/{function}");
        let every = format!("{named}:{}", super::EVERY_ADDRESS);
        let targets = facts.targets(plugin, function);
        let (entry, allowing) = if let Some(argument) = facts.entry_names(plugin, function) {
            let value = arguments
                .get(&argument)
                .and_then(serde_json::Value::as_str)
                .map(|value| format!("{named}:{value}"));
            (
                super::ServiceEntry::Value { argument },
                Vec::from_iter(value),
            )
        } else if let Some(target) = super::targets::left_out_every_address(&targets, arguments) {
            let argument = target.name.clone();
            (super::ServiceEntry::EveryAddress { argument }, vec![every])
        } else if targets.iter().any(|target| target.absent_all) {
            (super::ServiceEntry::Plain, vec![named.clone(), every])
        } else {
            (super::ServiceEntry::Plain, vec![named.clone()])
        };
        if self
            .file
            .service_functions
            .iter()
            .any(|listed| allowing.contains(listed))
        {
            return Verdict::admin("service_functions", None);
        }
        Verdict::refused(Rule::FunctionNotListed {
            function: named,
            entry,
        })
    }

    fn judge_source(&self, source: Option<PluginSource>) -> Verdict {
        let folder = match source {
            None => return Verdict::refused(Rule::PluginNotProvided),
            Some(PluginSource::Bundled) => return Verdict::PROVIDED,
            Some(PluginSource::Admin(folder)) => folder,
        };
        let allowed = self
            .file
            .allow_plugins
            .iter()
            .find(|entry| entry.folder == folder);
        match allowed {
            Some(entry) => Verdict::admin("allow_plugins", entry.added_by.as_ref()),
            None => Verdict::refused(Rule::PluginNotProvided),
        }
    }

    fn judge_remote(
        &self,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Verdict {
        let Some(call) = remote_call(arguments) else {
            return Verdict::refused(Rule::RemoteNotListed);
        };
        match self
            .file
            .allow_remote
            .iter()
            .find(|entry| entry.allows(&call))
        {
            Some(entry) => Verdict::admin("allow_remote", entry.added_by.as_ref()),
            None => Verdict::refused(Rule::RemoteNotListed),
        }
    }

    /// A `run_tool` step: the tool is a bundled script plugin, which needs
    /// no entry for its command, and its target arguments are judged as
    /// those of a script step. The host rules still hold: on a service,
    /// and on the CLI for a key file of the step or a check of the host
    /// key other than the known hosts, it needs an `allow_remote` entry
    /// that names the host, the user, the port, the key file and that
    /// check, whatever its command. A service has the SSH identity and the
    /// known hosts of its own user, which the caller does not own.
    fn judge_remote_tool(
        &self,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
        facts: &dyn StepFacts,
    ) -> Verdict {
        let tool = arguments.get("plugin").and_then(serde_json::Value::as_str);
        let bundled =
            tool.and_then(|tool| facts.plugin_source(tool)) == Some(PluginSource::Bundled);
        if !bundled {
            return Verdict::refused(Rule::PluginNotProvided);
        }
        // The arguments of the tool name its targets as on this host; the
        // types and bounds are checked with the declarations of the tool.
        let function = arguments
            .get("function")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let inner: std::collections::HashMap<String, serde_json::Value> = arguments
            .get("arguments")
            .and_then(serde_json::Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let tool = tool.unwrap_or_default();
        if let Some(rule) = exact_names(&inner, &declared_names(facts, tool, function)) {
            return Verdict::refused(rule);
        }
        // The entry of a marked function first: a caller without it learns
        // nothing of the targets list.
        let listed = self.judge_service_function(tool, function, &inner, facts);
        if matches!(listed, Verdict::Refused { .. }) {
            return listed;
        }
        let targets = self.judge_targets(
            &format!("{tool}/{function}"),
            &facts.targets(tool, function),
            &inner,
        );
        if matches!(targets, Verdict::Refused { .. }) {
            return targets;
        }
        let Some(call) = tool_call(arguments) else {
            return Verdict::refused(Rule::RemoteNotListed);
        };
        if call.is_plain() && self.seat == Seat::Cli {
            return Verdict::PROVIDED;
        }
        match self
            .file
            .allow_remote
            .iter()
            .find(|entry| entry.allows_the_host_of(&call))
        {
            Some(entry) => Verdict::admin("allow_remote", entry.added_by.as_ref()),
            None if self.seat == Seat::Service => Verdict::refused(Rule::RemoteHostNotListed),
            None => Verdict::refused(Rule::RemoteNotListed),
        }
    }

    /// The verdict on the OTLP endpoint of a k6 load, the `otel_endpoint`
    /// of the bundled load plugin: the host rules of an HTTP step. On a
    /// service it is a listed host; on the CLI it is no metadata or
    /// link-local address.
    fn judge_otel_endpoint(
        &self,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Verdict {
        let Some(endpoint) = arguments.get(OTEL_ENDPOINT) else {
            return Verdict::PROVIDED;
        };
        let text = match endpoint {
            serde_json::Value::String(text) if text.is_empty() => return Verdict::PROVIDED,
            serde_json::Value::String(text) => text,
            _ => return Verdict::refused(Rule::Http(super::HttpRule::UrlNotValid)),
        };
        match self.http_rules().judge_url(text, false) {
            Ok(_) => Verdict::PROVIDED,
            Err(rule) => Verdict::refused(Rule::Http(rule)),
        }
    }

    /// The verdict on the output of a k6 load, the `k6_out` of the bundled
    /// load plugin: an `influxdb` output, with its address or the local one
    /// k6 takes without, follows the host rules of an HTTP step. Every
    /// other output names no address: the plugin check allows only those.
    fn judge_k6_output(
        &self,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Verdict {
        let output = arguments.get(K6_OUT).and_then(serde_json::Value::as_str);
        let Some(rest) = output.and_then(|output| output.strip_prefix(INFLUXDB)) else {
            return Verdict::PROVIDED;
        };
        let address = match rest.strip_prefix('=') {
            Some(address) => address,
            None if rest.is_empty() => INFLUXDB_DEFAULT,
            None => return Verdict::PROVIDED,
        };
        match self.http_rules().judge_url(address, false) {
            Ok(_) => Verdict::PROVIDED,
            Err(rule) => Verdict::refused(Rule::Http(rule)),
        }
    }

    /// The verdict on the request of an HTTP step: its URL as the filled
    /// plan writes it. The tool judges each address again when it connects.
    fn judge_http(
        &self,
        arguments: &std::collections::HashMap<String, serde_json::Value>,
    ) -> Verdict {
        let carries = super::carries_server_value(arguments);
        let url = arguments.get("url").and_then(serde_json::Value::as_str);
        let judged = url
            .map_or(Err(super::HttpRule::UrlNotValid), |url| {
                self.http_rules().judge_url(url, carries).map(drop)
            })
            .and_then(|()| judge_headers(arguments.get("headers")))
            .and_then(|()| judge_body_regex(arguments.get("body_regex")));
        match judged {
            Ok(()) => Verdict::PROVIDED,
            Err(rule) => Verdict::refused(Rule::Http(rule)),
        }
    }

    fn judge_images(&self, images: &[Image]) -> Verdict {
        let mut verdict = Verdict::PROVIDED;
        for image in images.iter().filter(|image| !image.default) {
            if !self.file.images.contains(&image.name) {
                return Verdict::refused(Rule::ImageNotListed);
            }
            verdict = Verdict::admin("images", None);
        }
        verdict
    }
}

/// Whether `provider` sets a value that only Tumult sets: the event and
/// the activity it gives a control, in the environment of a `process`
/// step or as an argument of a `script` or `native` step. The judge
/// refuses such a step, with an entry or not.
#[must_use]
pub fn sets_a_control_variable(provider: &Provider) -> bool {
    match provider {
        Provider::Process { env, .. } => names_a_control_variable(env),
        Provider::Script { arguments, .. } | Provider::Native { arguments, .. } => {
            arguments.keys().any(|key| is_a_control_argument(key))
        }
    }
}

/// Whether the argument `key` of a `script` or `native` step names a value
/// that only Tumult gives a control. A script gets each argument in upper
/// case, so any case of the name is one.
#[must_use]
pub fn is_a_control_argument(key: &str) -> bool {
    let upper = key.to_uppercase();
    CONTROL_ARGUMENTS
        .iter()
        .any(|name| name.to_uppercase() == upper)
}

/// Whether `provider` sets, in the environment of a `process` step, a
/// variable no step may set: see
/// [`crate::spawn::environment::a_step_may_set`].
#[must_use]
pub fn sets_a_refused_variable(provider: &Provider) -> bool {
    let Provider::Process { env, .. } = provider else {
        return false;
    };
    env.keys()
        .any(|name| !crate::spawn::environment::a_step_may_set(name))
}

/// Whether `provider` sets a name that a step of a service may not set:
/// in the environment of a `process` step, any name of
/// [`crate::spawn::environment::a_service_step_may_set`]; as an argument of
/// a `script` step, which the script gets as `TUMULT_` and its name in
/// upper case, a folder or a value of the run. The arguments that name a
/// setting of the operator are judged by the rules of the plugin: refused,
/// or kept inside the folder of the files of a step.
#[must_use]
pub fn sets_a_setting_of_the_service(provider: &Provider) -> bool {
    use crate::spawn::environment::{a_service_step_may_set, names_a_folder_or_a_value_of_the_run};
    match provider {
        Provider::Process { env, .. } => env.keys().any(|name| !a_service_step_may_set(name)),
        Provider::Script { arguments, .. } => arguments.keys().any(|key| {
            names_a_folder_or_a_value_of_the_run(&format!("TUMULT_{}", key.to_uppercase()))
        }),
        Provider::Native { .. } => false,
    }
}

/// Whether the function or an argument name of a native step, as the fill
/// keeps them written, holds a placeholder: a name is structure, so a value
/// filled into it could come back in an error of the step.
fn names_a_placeholder(
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> bool {
    let placeholder = |text: &str| text.contains("${");
    placeholder(function) || arguments.keys().any(|key| placeholder(key))
}

/// Refuse a request header of an HTTP step that the client sets itself.
/// A `headers` that is not an object is left to the tool, which refuses it.
fn judge_headers(headers: Option<&serde_json::Value>) -> Result<(), super::HttpRule> {
    let Some(serde_json::Value::Object(headers)) = headers else {
        return Ok(());
    };
    if headers.keys().any(|name| super::is_a_client_header(name)) {
        return Err(super::HttpRule::HeaderNotAllowed);
    }
    if !headers.keys().all(|name| super::is_a_header_token(name)) {
        return Err(super::HttpRule::HeaderNameNotValid);
    }
    Ok(())
}

/// A `body_regex` written without a placeholder must compile within its
/// bound; one with a placeholder is judged when the step runs.
fn judge_body_regex(pattern: Option<&serde_json::Value>) -> Result<(), super::HttpRule> {
    match pattern.and_then(serde_json::Value::as_str) {
        Some(pattern) if !pattern.contains("${") => super::body_regex(pattern).map(drop),
        _ => Ok(()),
    }
}

/// Whether `env` names a variable that only Tumult sets.
fn names_a_control_variable(env: &std::collections::HashMap<String, String>) -> bool {
    CONTROL_VARIABLES.iter().any(|name| env.contains_key(*name))
}

/// The refusal of the two, else the one that names an admin entry.
fn first_refusal(first: Verdict, second: Verdict) -> Verdict {
    match (&first, &second) {
        (Verdict::Refused { .. }, _) => first,
        (_, Verdict::Refused { .. }) => second,
        (Verdict::Cleared { admin: Some(_) }, _) => first,
        _ => second,
    }
}
