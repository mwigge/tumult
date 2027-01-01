//! The secrets that a test reads of this server when it runs, for a person who
//! looks at it before its start: the name of the variable or the path of the
//! file, and whether the tool policy lists it. No secret is read to tell, and
//! nothing says whether the variable is set or the file is there.

use serde_json::{json, Value};
use tumult_core::tool_policy::{for_the_service, SourceRule, ToolPolicy};
use tumult_core::types::{Experiment, SecretValue};

use crate::error::ApiError;
use crate::ApiState;

/// What each of `tests`, experiments in TOON, reads of this server.
pub(crate) async fn secrets_read(
    state: &ApiState,
    tests: Vec<String>,
) -> Result<Vec<Value>, ApiError> {
    let sources = state.server_sources();
    super::off_the_server_threads(move || {
        let policy = sources();
        let policy = policy.as_deref();
        let read = |toon: &String| {
            let experiment = tumult_core::engine::parse_experiment(toon)?;
            Ok(Value::Array(reads_of(&experiment, policy)))
        };
        tests.iter().map(read).collect::<Result<Vec<_>, _>>()
    })
    .await?
    .map_err(|error: tumult_core::engine::EngineError| crate::sql_util::internal(error.to_string()))
}

/// The sentences that say what a person does before the start, of `reads`.
pub(crate) fn to_do_first(reads: &Value) -> impl Iterator<Item = &str> {
    let all = reads.as_array().into_iter().flatten();
    all.filter_map(|one| one["what_to_do"].as_str())
}

/// Each secret that `experiment` declares, as a page says it. The words of a
/// policy that was not taken are in its `Err`.
fn reads_of(experiment: &Experiment, policy: Result<&ToolPolicy, &String>) -> Vec<Value> {
    let secrets = experiment.secrets.iter();
    let secrets =
        secrets.flat_map(|(group, all)| all.iter().map(move |(key, from)| (group, key, from)));
    secrets
        .map(|(group, key, from)| {
            let (kind, name) = match from {
                SecretValue::Env { key } => ("variable", key.clone()),
                SecretValue::File { path } => ("file", path.display().to_string()),
            };
            let what_to_do = match policy {
                Ok(policy) => not_listed(from, policy),
                Err(why) => Some(why.clone()),
            };
            json!({
                "secret": format!("{group}.{key}"),
                "from": kind,
                "name": name,
                "listed": what_to_do.is_none(),
                "says": format!(
                    "When it runs, it reads the secret {group}.{key} from the {kind} {name} of \
                     this server. Tumult keeps that name, and never the value."
                ),
                "what_to_do": what_to_do,
            })
        })
        .collect()
}

/// What to do before a run may read the secret `from`; `None` when `policy`
/// lists it.
fn not_listed(from: &SecretValue, policy: &ToolPolicy) -> Option<String> {
    let (rule, what, command) = match from {
        SecretValue::Env { key } => (
            policy.reads_variable(key).err()?,
            "this variable",
            format!("allow-env {key}"),
        ),
        SecretValue::File { path } => (
            policy.lists_secret_file(path).err()?,
            "the folder of this file",
            "allow-secret-folder <folder>".to_string(),
        ),
    };
    if rule == SourceRule::ServiceVariable {
        return Some(
            "Tumult keeps this variable for itself, and no run reads it. Give the secret another \
             variable in its experiment."
                .to_string(),
        );
    }
    let how = format!(
        "The tool policy of this server does not list {what}, so the test cannot start yet. An \
         admin lists it with: tumult tools {command}"
    );
    Some(for_the_service(vec![how], policy).concat() + ".")
}
