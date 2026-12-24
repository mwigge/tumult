//! The functions that give the socket of Docker to a container as a file,
//! such as those of Pumba, and a machine whose steps reach Docker another
//! way. Such a step can not start there, so its plan is refused before
//! anyone approves it, where a missing program is.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tumult_core::tool_policy::{Place, PlanRefusal, RefusedStep, Rule, ToolPolicy};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::discovery::DiscoveryReport;
use tumult_plugin::manifest::Function;
use tumult_plugin::programs::starts_on;

/// The variable that says where Docker is. A step gets it, and the two
/// below, through `step_env` of the tool policy only. It wins over them.
const DOCKER_HOST: &str = "DOCKER_HOST";
/// The variable that names a context of the Docker CLI, which says where
/// Docker is.
const DOCKER_CONTEXT: &str = "DOCKER_CONTEXT";
/// The folder of the settings of the Docker CLI: `config.json`, which may
/// name a context, and the contexts. Without it the CLI looks in `HOME`, a
/// folder of the run that holds none.
const DOCKER_CONFIG: &str = "DOCKER_CONFIG";

/// The most bytes read of a file of the Docker CLI.
const MOST_BYTES: u64 = 1024 * 1024;

/// How the steps reach Docker.
#[derive(Debug, PartialEq, Eq)]
enum Reached {
    /// Through a socket.
    Socket,
    /// Another way, such as `tcp`. Never the address.
    Over(String),
    /// Through a context that can not be read.
    Unknown,
}

/// How the steps under `policy` reach Docker, as the Docker CLI decides it:
/// `DOCKER_HOST`, then `DOCKER_CONTEXT`, then the context of `config.json`.
fn reached(policy: &ToolPolicy) -> Reached {
    let passed = tumult_core::spawn::environment::passed_names(policy.step_env());
    let value = |name: &str| {
        let listed = passed.iter().any(|known| known == name);
        std::env::var_os(name).filter(|value| listed && !value.is_empty())
    };
    let host = value(DOCKER_HOST);
    if let Some(host) = host {
        return through(&host.to_string_lossy());
    }
    let folder = value(DOCKER_CONFIG).map(PathBuf::from);
    let context = match value(DOCKER_CONTEXT) {
        Some(name) => Some(name.to_string_lossy().into_owned()),
        None => match folder.as_deref().map_or(Ok(None), context_in_use) {
            Ok(name) => name,
            Err(Unreadable) => return Reached::Unknown,
        },
    };
    match context.as_deref() {
        // The context of this name is the default socket.
        None | Some("" | "default") => Reached::Socket,
        Some(name) => folder
            .and_then(|folder| host_of_context(&folder, name))
            .map_or(Reached::Unknown, |host| through(&host)),
    }
}

/// How `host`, an address as `DOCKER_HOST` holds it, reaches Docker.
fn through(host: &str) -> Reached {
    over(host).map_or(Reached::Socket, Reached::Over)
}

/// A file of the Docker CLI that is there and can not be read.
struct Unreadable;

/// The context that `config.json` in `folder` names: none without the file.
/// Nothing else of the file is kept, as it may hold a login.
fn context_in_use(folder: &Path) -> Result<Option<String>, Unreadable> {
    let path = folder.join("config.json");
    if folder.is_absolute() && std::fs::symlink_metadata(&path).is_err_and(is_not_there) {
        return Ok(None);
    }
    let config = read_json(&path).ok_or(Unreadable)?;
    match config.get("currentContext") {
        None | Some(Value::Null) => Ok(None),
        Some(name) => name
            .as_str()
            .map(|name| Some(name.to_string()))
            .ok_or(Unreadable),
    }
}

// `is_err_and` gives the error by value.
#[allow(clippy::needless_pass_by_value)]
fn is_not_there(error: std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound
}

/// The address of Docker in the context `name`, from the file the Docker
/// CLI keeps for it: its folder is the SHA-256 of the name.
fn host_of_context(folder: &Path, name: &str) -> Option<String> {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(name.as_bytes());
    let id: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let path = folder.join("contexts/meta").join(id).join("meta.json");
    let meta = read_json(&path)?;
    let host = meta.pointer("/Endpoints/docker/Host")?.as_str()?;
    host.contains("://").then(|| host.to_string())
}

/// The JSON of the plain file at `path`, an absolute one of at most
/// [`MOST_BYTES`].
fn read_json(path: &Path) -> Option<Value> {
    let there = std::fs::metadata(path).ok()?;
    if !path.is_absolute() || !there.is_file() || there.len() > MOST_BYTES {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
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
    let function = name.to_string();
    match reached(policy) {
        Reached::Socket => None,
        Reached::Over(over) => Some(Rule::DockerSocketNeeded { function, over }),
        Reached::Unknown => Some(Rule::DockerContextUnknown { function }),
    }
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
