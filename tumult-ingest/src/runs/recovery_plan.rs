//! Immutable target bindings for restart cleanup. Secret values are resolved
//! at execution/recovery time; only their original references are persisted.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tumult_core::engine::parse_experiment;
use tumult_core::runner::RunTraces;
use tumult_core::tool_policy::ToolPolicy;
use tumult_core::types::Experiment;

use super::queue::{prepare_definition, read_sources};

type PreparedRun = (Experiment, HashMap<String, String>);

#[derive(Serialize, Deserialize)]
pub(super) struct RecoveryPlan {
    definition: Experiment,
    vars: HashMap<String, String>,
    config_hash: String,
    /// What finds the processes of the run after a crash; `null` for an
    /// executor that starts none. A plan of an earlier version has no such
    /// field. Only written here: [`traces_in`] reads them, so traces that
    /// can not be read do not keep the rollback from its run.
    #[serde(skip_deserializing)]
    traces: Option<RunTraces>,
}

/// The traces in the stored plan `stored`, read apart from the rest of it:
/// what a run left is ended also when its rollback can not be filled.
/// `None` for a run of an earlier version, which stored none.
///
/// # Errors
///
/// The stored traces can not be read.
pub(super) fn traces_in(stored: &serde_json::Value) -> Option<Result<Option<RunTraces>, String>> {
    let traces = stored.get("traces")?;
    Some(
        serde_json::from_value(traces.clone())
            .map_err(|_| "the stored traces of the run can not be read".to_string()),
    )
}

impl RecoveryPlan {
    /// The plan of a run of `toon` with `vars`, its configuration read of
    /// the host as `policy` lists it.
    pub(super) fn capture(
        toon: &str,
        vars: &HashMap<String, String>,
        policy: &ToolPolicy,
    ) -> Result<Self, String> {
        let definition = parse_experiment(toon).map_err(|_| preparation_error("parse"))?;
        let read = read_sources(&definition, vars, policy).map_err(|error| safe_error(&error))?;
        Ok(Self {
            config_hash: configuration_hash(&read.config)?,
            definition,
            vars: vars.clone(),
            traces: None,
        })
    }

    /// The plan with the `traces` of its run.
    pub(super) fn with_traces(self, traces: Option<RunTraces>) -> Self {
        Self { traces, ..self }
    }

    /// The plan without its load, for a recovery: it runs the rollbacks
    /// only, as [`prepare_rollback`](super::queue::prepare_rollback) says.
    pub(super) fn without_load(mut self) -> Self {
        self.definition.load = None;
        self
    }

    /// Whether the run had values to fill in.
    pub(super) fn is_filled(&self) -> bool {
        tumult_core::engine::is_filled(&self.definition, !self.vars.is_empty())
    }

    /// The experiment as written: a text for a caller names what it names,
    /// never a value that was filled in.
    pub(super) fn written(&self) -> &Experiment {
        &self.definition
    }

    /// The run of the plan, its values read of the host as `policy` lists
    /// them.
    pub(super) fn prepare(&self, policy: &ToolPolicy) -> Result<PreparedRun, String> {
        let read = read_sources(&self.definition, &self.vars, policy)
            .map_err(|error| safe_error(&error))?;
        if configuration_hash(&read.config)? != self.config_hash {
            return Err(
                "configuration changed since execution; restore original bindings before cleanup"
                    .into(),
            );
        }
        prepare_definition(&self.definition, &self.vars, &read).map_err(|e| safe_error(&e))
    }
}

/// The error of a preparation as the run row keeps it. A refusal of the
/// values of the host is made of fixed words and the names of the
/// experiment as written, so it is kept. Any other diagnostic can quote a
/// value, so only its stage is kept.
fn safe_error(diagnostic: &str) -> String {
    if diagnostic.starts_with("sources:") {
        return diagnostic.to_string();
    }
    let stage = ["parse", "config", "secrets", "template", "validate"]
        .into_iter()
        .find(|stage| diagnostic.starts_with(&format!("{stage}:")))
        .unwrap_or("prepare");
    preparation_error(stage)
}

pub(super) fn preparation_error(stage: &str) -> String {
    format!("{stage}: execution inputs could not be prepared; check the definition and configured sources")
}

fn configuration_hash(config: &HashMap<String, String>) -> Result<String, String> {
    let sorted: std::collections::BTreeMap<_, _> = config.iter().collect();
    let bytes = serde_json::to_vec(&sorted).map_err(|e| e.to_string())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use tumult_test_utils::EnvGuard;

    use super::*;

    /// The policy of a service in `dir` that lists the folder of `secret`
    /// and the variables `env_names`.
    fn listing(
        dir: &std::path::Path,
        secret: Option<&std::path::Path>,
        env_names: &[&str],
    ) -> std::sync::Arc<ToolPolicy> {
        let folders: Vec<&std::path::Path> = secret
            .and_then(std::path::Path::parent)
            .into_iter()
            .collect();
        tumult_test_utils::tool_policy_listing(dir, env_names, &folders, &[])
    }

    /// A secret placed in a field that is not the value of a step argument
    /// is refused before it is read, and the error holds no value.
    #[test]
    fn a_secret_in_the_plugin_name_is_refused_before_it_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secrets").join("token");
        std::fs::create_dir(secret.parent().unwrap()).unwrap();
        let credential = "synthetic secret with whitespace";
        std::fs::write(&secret, credential).unwrap();
        let toon = format!(
            "title: safe failure\nsecrets:\n  service:\n    token:\n      type: file\n      path: {}\nmethod[1]:\n  - name: resolved plugin\n    activity_type: action\n    provider:\n      type: script\n      plugin: ${{secrets.service.token}}\n      function: run\n",
            secret.display()
        );
        let error = RecoveryPlan::capture(
            &toon,
            &HashMap::new(),
            &listing(dir.path(), Some(&secret), &[]),
        )
        .err()
        .unwrap();
        assert!(!error.contains(credential), "{error}");
        assert!(error.starts_with("sources:"), "{error}");
        assert!(
            error.contains("the field method[0].provider.plugin"),
            "{error}"
        );
    }

    #[test]
    fn snapshot_preserves_bindings_and_secret_references() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("secrets");
        std::fs::create_dir(&folder).unwrap();
        let secret = tempfile::NamedTempFile::new_in(&folder).unwrap();
        std::fs::write(secret.path(), "old-credential").unwrap();
        let policy = listing(dir.path(), Some(secret.path()), &[]);
        let toon = format!(
            r#"
title: recovery binding
configuration:
  namespace:
    type: inline
    value: original
secrets:
  service:
    token:
      type: file
      path: {}
method[1]:
  - name: inject
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: ${{target}}
rollbacks[1]:
  - name: cleanup
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[3]: ${{target}},${{config.namespace}},${{secrets.service.token}}
"#,
            secret.path().display()
        );
        let plan = RecoveryPlan::capture(
            &toon,
            &HashMap::from([("target".into(), "original-target".into())]),
            &policy,
        )
        .unwrap();
        let encoded = serde_json::to_string(&plan).unwrap();
        assert!(!encoded.contains("old-credential"));
        std::fs::write(secret.path(), "rotated-credential").unwrap();
        let restored: RecoveryPlan = serde_json::from_str(&encoded).unwrap();
        let (experiment, env) = restored.prepare(&policy).unwrap();
        let tumult_core::types::Provider::Process { arguments, .. } =
            &experiment.rollbacks[0].provider
        else {
            panic!("process rollback")
        };
        assert_eq!(
            arguments,
            &["original-target", "original", "rotated-credential"]
        );
        assert_eq!(env["TUMULT_SECRET_SERVICE_TOKEN"], "rotated-credential");
    }
    #[test]
    fn configuration_hash_matches_known_sha256_vector() {
        let config = HashMap::from([("a".to_string(), "b".to_string())]);
        assert_eq!(
            configuration_hash(&config).unwrap(),
            "db4a7ecb114bc66c623a06c4ff6fe8daa2f49cc270ebbf7a1f81e22ab061c837"
        );
    }
    #[test]
    fn environment_configuration_is_hashed_and_drift_refuses_cleanup() {
        let mut env = EnvGuard::lock();
        const KEY: &str = "RECOVERY_TEST_CONFIG_SECRET";
        env.set(KEY, "original-sensitive-value");
        let toon = format!("title: binding\nconfiguration:\n  target:\n    type: env\n    key: {KEY}\nmethod[1]:\n  - name: action\n    activity_type: action\n    provider:\n      type: process\n      path: echo\n      arguments[1]: ${{config.target}}\n");
        let dir = tempfile::tempdir().unwrap();
        let policy = listing(dir.path(), None, &[KEY]);
        let plan = RecoveryPlan::capture(&toon, &HashMap::new(), &policy).unwrap();
        assert!(!serde_json::to_string(&plan)
            .unwrap()
            .contains("original-sensitive-value"));
        env.set(KEY, "changed-destination");
        assert!(plan
            .prepare(&policy)
            .unwrap_err()
            .contains("configuration changed"));
        env.set(KEY, "original-sensitive-value");
        assert!(plan.prepare(&policy).is_ok());
    }
}
