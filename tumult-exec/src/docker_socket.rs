//! The functions that give the socket of Docker to a container as a file,
//! such as those of Pumba, and a machine whose steps reach Docker another
//! way. Such a step can not start there, so its plan is refused before
//! anyone approves it, where a missing program is.

use std::ffi::OsStr;

use tumult_core::tool_policy::{Place, PlanRefusal, RefusedStep, Rule, ToolPolicy};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::discovery::DiscoveryReport;
use tumult_plugin::manifest::Function;
use tumult_plugin::programs::starts_on;

/// The variable that says where Docker is. A step gets it through
/// `step_env` of the tool policy only.
const DOCKER_HOST: &str = "DOCKER_HOST";

/// How the steps under `policy` reach Docker when it is not through a
/// socket, such as `tcp`. Never the address.
pub(crate) fn not_a_socket(policy: &ToolPolicy) -> Option<String> {
    let passed = tumult_core::spawn::environment::passed_names(policy.step_env());
    if !passed.iter().any(|name| name == DOCKER_HOST) {
        return None;
    }
    over(&std::env::var(DOCKER_HOST).ok()?)
}

/// The scheme of the address `host` when it is no socket. An address with
/// no scheme is left to Docker, which refuses it.
fn over(host: &str) -> Option<String> {
    let (scheme, _) = host.split_once("://")?;
    let plain = !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric());
    match scheme {
        "unix" => None,
        _ if plain => Some(scheme.to_string()),
        _ => Some("another way".to_string()),
    }
}

/// Whether `function` gives the socket to a container when its programs are
/// looked up on `path`: not when it finds the other program of its list.
fn needs_it(function: &Function<'_>, path: &OsStr) -> bool {
    function.docker_socket && starts_on("docker", function.programs, path)
}

/// The rule that refuses `name`, a `<plugin>/<function>`, under `policy`.
pub(crate) fn rule_of(
    name: &str,
    function: &Function<'_>,
    policy: &ToolPolicy,
    path: &OsStr,
) -> Option<Rule> {
    if !needs_it(function, path) {
        return None;
    }
    Some(Rule::DockerSocketNeeded {
        function: name.to_string(),
        over: not_a_socket(policy)?,
    })
}

/// Each step of `experiment` that needs the socket where the steps have
/// none, or `None`.
pub(crate) fn refusal(
    experiment: &Experiment,
    plugins: &DiscoveryReport,
    policy: &ToolPolicy,
    path: &OsStr,
) -> Option<PlanRefusal> {
    let refused: Vec<RefusedStep> = Place::providers_of(experiment)
        .into_iter()
        .filter_map(|(place, provider)| {
            let Provider::Script {
                plugin, function, ..
            } = provider
            else {
                return None;
            };
            let declared = plugins.find(plugin)?.manifest.function(function)?;
            let rule = rule_of(&format!("{plugin}/{function}"), &declared, policy, path)?;
            Some(RefusedStep { place, rule })
        })
        .collect();
    (!refused.is_empty()).then_some(PlanRefusal::Steps(refused))
}

#[cfg(test)]
mod tests {
    use super::over;

    #[test]
    fn only_a_unix_address_is_a_socket_and_the_address_is_never_told() {
        for (host, said) in [
            ("tcp://docker-proxy:2375", Some("tcp")),
            ("ssh://ops@docker.internal", Some("ssh")),
            ("unix:///var/run/docker.sock", None),
            ("", None),
            ("docker-proxy:2375", None),
            ("://x", Some("another way")),
            ("a b://x", Some("another way")),
        ] {
            assert_eq!(over(host).as_deref(), said, "{host}");
        }
    }
}
