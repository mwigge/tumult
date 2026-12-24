//! What each rule of the tool policy says to a person: what the step does,
//! why Tumult does not run it, and what to do next. The CLI, the API, the
//! MCP server and Krönika all show these words, so they are written once.
//!
//! A text names an argument, a function or a day, never a value of the
//! step: a remote caller may read it.

use super::refusal::HOW_TO_ALLOW_STEP;
use super::{HttpRule, Rule};

/// Where the page is that shows what an experiment may run.
const TOOLS_PAGE: &str = "https://tumult.rs/plugins/";

/// The three parts of a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleWords {
    /// What the step does, to read after its name: `starts a program of its
    /// own`.
    pub what: String,
    /// Why Tumult does not run it: whole sentences.
    pub why: String,
    /// What to do next: whole sentences, with the person who may do it.
    pub next: String,
}

impl RuleWords {
    fn new(what: impl Into<String>, why: impl Into<String>, next: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            why: why.into(),
            next: next.into(),
        }
    }

    /// The refusal of `owner`, such as `step 'break'`, in one line.
    #[must_use]
    pub fn of(&self, owner: &str) -> String {
        format!("{owner} {}. {} {}", self.what, self.why, self.next)
    }
}

/// `Ask an admin, who can <what> with: tumult tools <command>`.
fn ask(what: &str, command: &str) -> String {
    format!("Ask an admin, who can {what} with: tumult tools {command}")
}

/// `text`, or the way of the admin in `ask`.
fn or_ask(text: &str, what: &str, command: &str) -> String {
    format!("{text} Or ask an admin, who can {what} with: tumult tools {command}")
}

impl Rule {
    /// What the refusal says to a person.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One arm for each rule, side by side.
    pub fn words(&self) -> RuleWords {
        match self {
            Self::Http(rule) => rule.words(),
            Self::EntryExpired { on } => RuleWords::new(
                format!("may not run any more: its permission ended on {on}"),
                "An admin allowed it until that day.",
                ask("allow it again", HOW_TO_ALLOW_STEP),
            ),
            Self::PluginNotProvided => RuleWords::new(
                "uses a plugin that is not a part of Tumult",
                "Tumult runs only its own plugins and those an admin allowed, unchanged.",
                or_ask(
                    &format!("Use a plugin of Tumult: {TOOLS_PAGE}."),
                    "allow this one",
                    "allow-plugin <folder>",
                ),
            ),
            Self::RemoteNotListed => RuleWords::new(
                "runs a command on another machine",
                "Tumult does that only for a command an admin allowed, with the same user, port, \
                 key file and check of the host key.",
                ask("allow it", HOW_TO_ALLOW_STEP),
            ),
            Self::RemoteHostNotListed => RuleWords::new(
                "signs in to another machine that this server may not sign in to",
                "An admin lists each machine, with its user and its port.",
                ask("allow it", HOW_TO_ALLOW_STEP),
            ),
            Self::ImageNotListed => RuleWords::new(
                "starts a container image that is not allowed",
                "Tumult starts only its own default images and those an admin listed.",
                "Leave the image out to use the default one. Or ask an admin to add this image to \
                 the list images of the tool policy file.",
            ),
            Self::LoadToolNotProvided => RuleWords::new(
                "uses a load tool that Tumult does not have",
                "Tumult makes load with k6 or oha.",
                "Set the tool of the load to k6 or oha.",
            ),
            Self::ProcessNotListed => RuleWords::new(
                "starts a program of its own",
                "Tumult runs only the tools it provides and the programs an admin allowed.",
                or_ask(
                    "Use a tool of Tumult, such as tumult-http for a health check. tumult \
                     discover lists them.",
                    "allow this step",
                    HOW_TO_ALLOW_STEP,
                ),
            ),
            Self::ControlVariableSet => RuleWords::new(
                "sets a value that only Tumult sets",
                "TUMULT_CONTROL_EVENT, TUMULT_CONTROL_ACTIVITY, control_event and \
                 control_activity tell a control what happens in the run.",
                "Remove that value from the step.",
            ),
            Self::ServiceStepVariableRefused => RuleWords::new(
                "sets a setting of this server",
                "Only the operator of the server sets a value such as TUMULT_K6_BINARY, \
                 TUMULT_PUMBA_IMAGE, TUMULT_RUN_DIR, TUMULT_FILES_DIR, or a TUMULT_CONFIG_ or \
                 TUMULT_SECRET_ name.",
                "Remove it from the step. If the run needs it, ask an admin to set it for the \
                 server.",
            ),
            Self::NoopServerValue => RuleWords::new(
                "does nothing, and its text holds a secret or a value of this server",
                "That text goes into the record of the run, where others can read it.",
                "Remove the secret or the value from the text.",
            ),
            Self::StepVariableRefused => RuleWords::new(
                "sets an environment variable that a step may not set",
                "Such a variable can change which program starts or where it connects. They are \
                 PATH, HOME, IFS, ENV, BASH_ENV, PYTHONPATH, NODE_OPTIONS, KUBECONFIG, the proxy \
                 variables, each name that starts with LD_, DYLD_, GIT_, SSH_, DOCKER_, K6_ or \
                 OTEL_, and the secrets of Tumult.",
                or_ask(
                    "Remove the variable from the env of the step.",
                    "pass some of them to every step",
                    "allow-step-env <NAME>",
                ),
            ),
            Self::FunctionNotListed { function, entry } => RuleWords::new(
                format!("uses {function}, which this server runs only when it is listed"),
                "An admin lists each function that can do much harm.",
                ask(
                    "list it",
                    &format!("allow-function {}", entry.command(function)),
                ),
            ),
            Self::TargetEveryAddress { argument, function } => RuleWords::new(
                format!("uses {function} and names no {argument}"),
                format!("Without {argument} the step reaches every address."),
                or_ask(
                    &format!("Give the step its {argument}."),
                    "allow every address",
                    &format!("allow-function {function} --for every-address"),
                ),
            ),
            Self::CloudNotListed { function } => RuleWords::new(
                format!("calls the cloud function {function}, which is not listed"),
                "This server uses its own cloud account, so an admin lists each function.",
                ask("list it", "allow-cloud <provider>/<function>"),
            ),
            Self::CloudDestroys { function } => RuleWords::new(
                format!("calls the cloud function {function}, which destroys what it reaches"),
                "An admin lists such a function in a form of its own, with a ! at the end.",
                ask("do that", "allow-cloud '<provider>/<function>!'"),
            ),
            Self::ClusterWide => RuleWords::new(
                "reaches the whole Kubernetes cluster",
                "On this server a step stays inside one namespace that an admin listed.",
                "Name the namespace in the step. A step on a whole node runs only with the CLI, \
                 on your own machine.",
            ),
            Self::NetworkPolicyNamespace => RuleWords::new(
                "has a network policy for another namespace than its own",
                "The policy would reach pods that the step does not name.",
                "Remove the namespace from the policy, or write the namespace of the step there.",
            ),
            Self::DockerSocketNeeded { function, over } => RuleWords::new(
                format!("uses {function}, which needs the Docker socket"),
                format!("This machine reaches Docker over {over}, not over the socket."),
                "Use a function of tumult-containers. Or run the step where DOCKER_HOST is not \
                 set, or names a unix:// socket.",
            ),
            Self::DockerContextUnknown { function } => RuleWords::new(
                format!("uses {function}, which needs the Docker socket"),
                "Tumult cannot tell how this machine reaches Docker: it cannot read the Docker \
                 context of the steps.",
                "Ask an admin to set DOCKER_HOST to a unix:// socket and to list it under \
                 step_env. Or to pass the folder that holds the context as DOCKER_CONFIG.",
            ),
            Self::NativeNameFilled => RuleWords::new(
                "has a ${...} in the name of its function or of an argument",
                "Only a value may be filled in, so that the plan shows what the step calls.",
                "Write the whole name in the file.",
            ),
            Self::TargetNotListed { argument } => RuleWords::new(
                format!("names a target in {argument} that is not listed"),
                "This server reaches only the targets that an admin listed.",
                ask("list it", "allow-target <target>"),
            ),
            Self::TargetMetadata { argument } => RuleWords::new(
                format!("names an address of the network or the cloud itself in {argument}"),
                "Such an address, link-local or for cloud metadata, can give away the keys of the \
                 machine.",
                or_ask(
                    "Name the address of your own service.",
                    "allow this exact one",
                    "allow-target <target>",
                ),
            ),
            Self::TargetNotAHost { argument } => RuleWords::new(
                format!("has no plain host name or address in {argument}"),
                "Tumult takes only a form that every tool reads the same way.",
                "Write a name such as shop.example.com, an address such as 10.0.0.5, or an IPv6 \
                 address.",
            ),
            Self::TargetNotAPort { argument } => RuleWords::new(
                format!("has no plain port number in {argument}"),
                "A port is a number from 1 to 65535, with no sign and no zero in front.",
                "Correct the number.",
            ),
            Self::ArgumentNameTwice { argument } => RuleWords::new(
                format!("names the argument `{argument}` twice, once in another case"),
                "Tumult cannot know which one you mean.",
                "Remove one of the two.",
            ),
            Self::ArgumentNameCase { argument } => RuleWords::new(
                format!("writes the argument `{argument}` in another case"),
                "Large and small letters count in the name of an argument.",
                format!("Write it as `{argument}`."),
            ),
            Self::ArgumentForm { argument, function } => RuleWords::new(
                format!("has a value in `{argument}` that {function} does not take"),
                "The value is not in the form of this argument.",
                "Correct the value. An id of a cloud has the form that the cloud gives it.",
            ),
            Self::ArgumentNotDeclared { argument, function } => RuleWords::new(
                format!("gives {function} the argument `{argument}`, which it does not take"),
                "The function would never read it.",
                "Correct the name or remove it. tumult discover --plugin <plugin> lists the \
                 arguments.",
            ),
        }
    }
}

impl HttpRule {
    /// What the refusal says to a person.
    #[must_use]
    pub fn words(&self) -> RuleWords {
        match self {
            Self::UrlNotValid => RuleWords::new(
                "has no url that Tumult can call",
                "A url starts with http:// or https://, names a host, and holds no user and no \
                 password.",
                "Write it in full, such as http://localhost:8080/health.",
            ),
            Self::MetadataAddress => RuleWords::new(
                "calls an address of the network or the cloud itself",
                "Such an address, link-local or for cloud metadata, can give away the keys of the \
                 machine.",
                or_ask(
                    "Call the address of your own service.",
                    "allow this exact host",
                    "allow-host <host>",
                ),
            ),
            Self::LocalAddress => RuleWords::new(
                "calls an address of this machine or of its private network",
                "A server does that only for a host that an admin listed by its exact name.",
                ask("list it", "allow-host <host>"),
            ),
            Self::HostNotListed => RuleWords::new(
                "sends a secret, or a value of the environment, to a host that is not listed",
                "Tumult sends such a value only to a host that an admin listed.",
                or_ask(
                    "Remove the secret or the value from the step.",
                    "list the host",
                    "allow-host <host>",
                ),
            ),
            Self::ServiceHostNotListed => RuleWords::new(
                "calls a host that is not listed",
                "This server calls only the hosts that an admin listed.",
                ask("list it", "allow-host <host>"),
            ),
            Self::HeaderNotAllowed => RuleWords::new(
                "sets a header that Tumult sets itself",
                "They are Host, Content-Length, Transfer-Encoding, Connection, Upgrade, TE, \
                 Trailer, Keep-Alive and each header that starts with Proxy-.",
                "Remove that header from the step.",
            ),
            Self::HeaderNameNotValid => RuleWords::new(
                "has a header with a name that is not valid",
                "A name holds only letters, digits and !#$%&'*+-.^_`|~ with no space.",
                "Correct the name of the header.",
            ),
            Self::BodyRegexNotValid => RuleWords::new(
                "has a body_regex that Tumult cannot use",
                "It must be a regular expression of at most 1024 bytes, and not a very large one.",
                "Correct or shorten it. For a plain text use body_contains.",
            ),
            Self::RedirectCarries => RuleWords::new(
                "sent a secret, or a value of the environment, and was sent on to another host",
                "Tumult does not take such a value to a host that the step does not name.",
                "Write the last address in the url of the step.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_reads_as_one_line_after_the_name_of_its_step() {
        assert_eq!(
            Rule::LoadToolNotProvided.words().of("the load"),
            "the load uses a load tool that Tumult does not have. Tumult makes load with k6 or \
             oha. Set the tool of the load to k6 or oha."
        );
    }

    #[test]
    fn a_rule_alone_speaks_of_the_step() {
        let rule = Rule::TargetNotAPort {
            argument: "port".into(),
        };
        assert_eq!(rule.to_string(), rule.words().of("the step"));
        assert!(rule
            .to_string()
            .starts_with("the step has no plain port number in port. A port is"));
        let http = HttpRule::UrlNotValid;
        assert_eq!(http.to_string(), Rule::Http(http).to_string());
    }
}
