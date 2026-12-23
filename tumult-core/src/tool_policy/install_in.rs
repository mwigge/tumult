//! The `install_in` list: the environments in which a run installs the
//! packages that its bundled tools lack, and what the journal keeps of it.

use serde::{Deserialize, Serialize};

use super::{ToolPolicy, ToolPolicyRecord};
use crate::environment::{env_class, EnvClass};
use crate::types::Experiment;

/// Why `name` may not be an entry of `install_in`: `None` when it may.
pub(super) fn refusal(name: &str) -> Option<String> {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !plain {
        return Some(format!(
            "{name:?} in install_in is not the exact name of an environment: letters, digits, \
             '-', '_' and '.' only"
        ));
    }
    (env_class(name) == EnvClass::Production).then(|| {
        format!(
            "the environment {name} in install_in counts as production, and a run never installs \
             a package there. Install it by hand with: tumult tools install <tool>"
        )
    })
}

/// Who asked for a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskedBy {
    /// A person, with `tumult tools install`.
    Person,
    /// The `install_in` list of the tool policy.
    Setting,
}

impl AskedBy {
    /// The word a journal and a log line hold.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Setting => "setting",
        }
    }
}

/// One package that Tumult installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageRecord {
    /// The name of the package.
    pub name: String,
    /// The version the package manager says it installed, or `unknown`.
    pub version: String,
    /// The package manager: `apt`, `apk`, `dnf`, `pacman` or `brew`.
    pub manager: String,
    /// Who asked for it.
    pub asked_by: AskedBy,
}

impl PackageRecord {
    /// Each of `packages` with its version, its manager and who asked:
    /// `None` for no package.
    #[must_use]
    pub fn all_in_words<'a>(packages: impl IntoIterator<Item = &'a Self>) -> Option<String> {
        let named: Vec<String> = packages
            .into_iter()
            .map(|package| {
                format!(
                    "{} {} with {}, asked by the {}",
                    package.name,
                    package.version,
                    package.manager,
                    package.asked_by.as_str()
                )
            })
            .collect();
        (!named.is_empty()).then(|| named.join("; "))
    }
}

impl Experiment {
    /// Whether the experiment says that its target is in production.
    #[must_use]
    pub fn targets_production(&self) -> bool {
        self.target
            .as_ref()
            .and_then(|target| target.environment.as_deref())
            .is_some_and(|name| env_class(name) == EnvClass::Production)
    }
}

impl ToolPolicyRecord {
    /// `record` with the `packages` that were installed for the run. A run
    /// that installed none keeps `record` as it is.
    #[must_use]
    pub fn with_packages(record: Option<Self>, packages: Vec<PackageRecord>) -> Option<Self> {
        if packages.is_empty() {
            return record;
        }
        let mut record = record.unwrap_or_default();
        record.packages.extend(packages);
        Some(record)
    }
}

impl ToolPolicy {
    /// This policy for a run in `environment`, the one its operator or the
    /// daemon names. Never pass one that only the experiment names.
    #[must_use]
    pub fn in_environment(self, environment: Option<&str>) -> Self {
        Self {
            environment: environment.map(str::to_string),
            ..self
        }
    }

    /// This policy for a check of a plan that names no environment yet: as
    /// for a run in the first one that `install_in` lists. A policy that has
    /// an environment keeps it.
    #[must_use]
    pub fn in_a_listed_environment(mut self) -> Self {
        if self.environment.is_none() {
            self.environment = self.file.install_in.first().cloned();
        }
        self
    }

    /// The environment in which a run of `experiment` installs the packages
    /// its bundled tools lack: the one of the run, when `install_in` lists
    /// it. `None` when it lists none, and when the experiment says that its
    /// target is in production.
    #[must_use]
    pub fn installs_for(&self, experiment: &Experiment) -> Option<&str> {
        let environment = self.environment.as_deref()?;
        let listed = self.file.install_in.iter().any(|name| name == environment);
        (listed && !experiment.targets_production()).then_some(environment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_policy::{PolicyError, Seat};
    use crate::types::ExperimentTarget;

    fn read(text: &str) -> Result<ToolPolicy, PolicyError> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, text).unwrap();
        ToolPolicy::load_first(&[path])
    }

    fn aimed_at(environment: Option<&str>) -> Experiment {
        Experiment {
            target: Some(ExperimentTarget {
                system: "shop".into(),
                technology: None,
                environment: environment.map(str::to_string),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        }
    }

    #[test]
    fn a_file_that_lets_a_run_install_in_production_is_refused_with_its_line() {
        for name in ["prod", "Production", "eu-prod", "prod1", "live.eu"] {
            for seat in [Seat::Cli, Seat::Service] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("tools.toon");
                std::fs::write(&path, format!("images[1]: x\ninstall_in[2]: lab,{name}\n"))
                    .unwrap();
                let error = ToolPolicy::load_first_on(&[path], seat).unwrap_err();
                let said = error.to_string();
                assert!(said.contains("line 2: "), "{said}");
                assert!(said.contains("counts as production"), "{said}");
            }
        }
    }

    #[test]
    fn an_entry_that_is_no_exact_name_is_refused() {
        for entry in ["\"\"", "\"*\"", "\"lab*\"", "\" lab\"", "\"a b\""] {
            let error = read(&format!("install_in[1]: {entry}\n")).unwrap_err();
            assert!(
                error.to_string().contains("exact name of an environment"),
                "{entry}: {error}"
            );
        }
    }

    #[test]
    fn a_run_installs_only_in_a_listed_environment_that_is_not_only_of_the_experiment() {
        let policy = read("install_in[2]: lab,staging-1\n").unwrap();
        let plain = Experiment::default();
        let within = |name: Option<&str>| policy.clone().in_environment(name);

        assert_eq!(within(Some("lab")).installs_for(&plain), Some("lab"));
        assert_eq!(
            within(Some("staging-1")).installs_for(&aimed_at(Some("test"))),
            Some("staging-1")
        );
        for other in [None, Some("dev"), Some("LAB"), Some("lab-2"), Some("")] {
            assert_eq!(within(other).installs_for(&plain), None, "{other:?}");
        }
        assert_eq!(within(None).installs_for(&aimed_at(Some("lab"))), None);
        let checked = |name| within(name).in_a_listed_environment();
        assert_eq!(checked(None).installs_for(&plain), Some("lab"));
        assert_eq!(checked(Some("dev")).installs_for(&plain), None);
    }

    #[test]
    fn a_target_in_production_installs_nothing_in_any_environment() {
        let policy = read("install_in[1]: lab\n")
            .unwrap()
            .in_environment(Some("lab"));
        assert_eq!(policy.installs_for(&aimed_at(None)), Some("lab"));
        assert_eq!(policy.installs_for(&aimed_at(Some("prod-eu"))), None);
    }

    #[test]
    fn a_policy_without_the_list_installs_nothing() {
        let policy = ToolPolicy::without_file().in_environment(Some("lab"));
        assert_eq!(policy.installs_for(&Experiment::default()), None);
    }

    #[test]
    fn the_record_keeps_each_package_and_who_asked_for_it() {
        let package = PackageRecord {
            name: "stress-ng".into(),
            version: "0.17".into(),
            manager: "apt".into(),
            asked_by: AskedBy::Setting,
        };
        assert_eq!(ToolPolicyRecord::with_packages(None, Vec::new()), None);
        let record = ToolPolicyRecord::with_packages(None, vec![package.clone()]).unwrap();
        let written = serde_json::to_value(&record).unwrap();
        assert_eq!(
            written["packages"],
            serde_json::json!([{
                "name": "stress-ng", "version": "0.17", "manager": "apt", "asked_by": "setting"
            }])
        );
        let read: ToolPolicyRecord = serde_json::from_value(written).unwrap();
        assert_eq!(read.packages, std::slice::from_ref(&package));
        // A journal of an older version has no such list.
        let old: ToolPolicyRecord = serde_json::from_str("{\"digest\":\"\"}").unwrap();
        assert!(old.packages.is_empty());
        assert_eq!(PackageRecord::all_in_words([]), None);
        assert_eq!(
            PackageRecord::all_in_words([&package, &package]).unwrap(),
            "stress-ng 0.17 with apt, asked by the setting; stress-ng 0.17 with apt, asked by \
             the setting"
        );
        assert_eq!(AskedBy::Person.as_str(), "person");
        assert_eq!(AskedBy::Setting.as_str(), "setting");
    }
}
