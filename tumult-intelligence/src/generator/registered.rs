//! The targets the lake knows by their registered definitions, and the
//! candidates of the generator for them. A definition names its target
//! system, technology and environment, and its steps name the values a
//! step can aim at: the container, the host, the URL.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tumult_core::types::{holds_a_key, ActivityType, Experiment, LoadTool, Provider};
use tumult_lake::{
    AlertReader, AnalyticsError, AnalyticsStore, QueryRow, Reader, Store, StoreError,
};
use tumult_plugin::discovery::DiscoveryReport;

use super::alerts::{AlertSuggestions, PutAway};
use super::causes::{TestOfCause, TestState};
use super::draft::names_this_machine;
use super::fit::{script_sources, ArgumentSource, FitTable, Property};
use super::generate::{
    draft_of, from_alerts, from_causes, generate, Candidate, Confirmed, Generated, NotDrafted,
    MAX_LIMIT,
};
use super::knowledge::Knowledge;
use super::ownership::{
    is_its_address, leave_out_other_systems, share_how_they_are_reached, take_its_server, StepRead,
    OF_NO_SERVER,
};
use super::refusal::Refusal;
use super::rules::{Fired, LONG_AGO_NS};
use super::secret::Given;
use super::target::{secret_in_address, Check, Table, Target};

/// Each version of each registered experiment definition, the newest of a
/// name first. A `GameDay` is a campaign of definitions, not one experiment,
/// and a draft came from the generator: it is no new target.
const DEFINITIONS: &str = "\
SELECT
    r.name,
    r.definition_toon
FROM run_registry AS r
WHERE r.kind IS NULL
ORDER BY r.name, r.registered_at_ns DESC, r.definition_toon";

/// The targets of the registered definitions, and the names of those that
/// do not parse.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Registered {
    pub targets: Vec<Target>,
    /// Definitions the generator could not read, with the reason.
    pub unreadable: Vec<String>,
}

/// Where each argument of `plugin::function` takes its value from, by its
/// name: from the fit table, else from the declarations of its manifest.
fn arguments_declared(
    table: &FitTable,
    plugins: &DiscoveryReport,
    plugin: &str,
    function: &str,
) -> BTreeMap<String, ArgumentSource> {
    let of_the_manifest = || {
        let manifest = &plugins.find(plugin)?.manifest;
        let declared = manifest.function(function)?;
        Some(script_sources(manifest, declared.arguments))
    };
    let arguments = match table.entry(plugin, function) {
        Some(entry) => entry.arguments.clone(),
        None => of_the_manifest().unwrap_or_default(),
    };
    arguments.into_iter().map(|a| (a.name.clone(), a)).collect()
}

/// The arguments of a step, as text.
fn arguments_of(provider: &Provider) -> Option<(&str, &str, BTreeMap<String, String>)> {
    let (plugin, function, arguments) = match provider {
        Provider::Native {
            plugin,
            function,
            arguments,
        }
        | Provider::Script {
            plugin,
            function,
            arguments,
            ..
        } => (plugin, function, arguments),
        Provider::Process { .. } => return None,
    };
    let text = arguments
        .iter()
        .map(|(name, value)| {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_string);
            (name.clone(), value)
        })
        .collect();
    Some((plugin.as_str(), function.as_str(), text))
}

/// The target `experiment` names, with the address its load goes to and the
/// values its steps aim at: those of the one server that the target is, from one
/// step. `None` when it names no target.
#[must_use]
pub fn target_of_definition(
    id: &str,
    experiment: &Experiment,
    table: &FitTable,
    plugins: &DiscoveryReport,
    source: &str,
) -> Option<Target> {
    let declared = experiment.target.as_ref()?;
    let mut target = Target::new(id, &declared.system, "ext");
    target.technology.clone_from(&declared.technology);
    target.environment.clone_from(&declared.environment);
    target.source = source.to_string();
    let looks = || {
        let steady_state = experiment.steady_state_hypothesis.iter();
        steady_state.flat_map(|hypothesis| &hypothesis.probes)
    };
    let steps: Vec<StepRead> = experiment
        .method
        .iter()
        .chain(looks())
        .filter_map(|step| {
            let (plugin, function, mut arguments) = arguments_of(&step.provider)?;
            let declared = arguments_declared(table, plugins, plugin, function);
            let of_a_secret = declared.values().filter(|argument| argument.secret);
            let secrets = of_a_secret
                .filter_map(|argument| {
                    let value = arguments.remove(&argument.name)?;
                    let given = Given::read(&value, &experiment.secrets);
                    Some((argument.name.clone(), given))
                })
                .collect();
            Some(StepRead {
                plugin: plugin.to_string(),
                acts: step.activity_type == ActivityType::Action,
                declared,
                arguments,
                secrets,
            })
        })
        .collect();
    take_its_server(&mut target, &steps, table, source);
    // The address a person put a load on comes before one a step looks at,
    // and of these only one of the target itself.
    let load = experiment.load.as_ref().filter(|l| l.tool == LoadTool::Oha);
    let of_a_load = load.map(|load| load.script.to_string_lossy().into_owned());
    let looked_at: Vec<String> = steps
        .iter()
        .flat_map(|step| step.given(&[Property::Url]).collect::<Vec<_>>())
        .map(|(_, url)| url.to_string())
        .collect();
    // One of this machine gives no load, and the reason says that it is one.
    let own = looked_at.iter().find(|url| is_its_address(&target, url));
    let here = || looked_at.iter().find(|url| names_this_machine(url));
    let url = of_a_load.or_else(|| own.or_else(here).cloned());
    if let Some(url) = url {
        target.set(Property::Url, &url, source);
    }
    // The health of the target is what its steady state reads of it. A check of
    // the method can wait for a failure, and one of another host is of another
    // system.
    target.check = looks()
        .filter_map(|step| check_of(&step.provider, source))
        .find(|check| is_its_address(&target, &check.url));
    // What names no server, such as the name and the namespace of a
    // deployment, comes from one step too: one that names pods, if any does.
    let step_with = |of: &'static [Property]| {
        steps
            .iter()
            .find(move |step| step.given(of).next().is_some())
    };
    let named = step_with(&[Property::Selector]).or_else(|| step_with(&OF_NO_SERVER));
    for (property, value) in named.iter().flat_map(|step| step.given(&OF_NO_SERVER)) {
        target.set(property, value, source);
    }
    target.table = steps.iter().find_map(|step| {
        let one = |of: &'static [Property]| step.given(of).next().map(|(_, value)| value);
        Some(Table {
            database: one(&[Property::Database])?.to_string(),
            name: one(&[Property::Table])?.to_string(),
            source: source.to_string(),
        })
    });
    target.keep_its_table();
    target.leave_out_secret_addresses();
    Some(target)
}

/// The arguments of `tumult-http::check` that say what a healthy answer is.
/// The others can hold a secret, as a header does.
const OF_A_CHECK: [&str; 8] = [
    "url",
    "method",
    "expect_status",
    "body_contains",
    "body_regex",
    "json_pointer",
    "json_equals",
    "timeout_s",
];

/// Whether `value`, a part of the answer that a check waits for, looks like a
/// secret: it names one, such as a token, or holds a long run of letters and
/// digits. A short password reads as any other word, so no rule finds it.
fn looks_like_a_secret(value: &serde_json::Value) -> bool {
    const WORDS: [&str; 3] = ["password", "secret", "token"];
    let text = value.to_string().to_lowercase();
    WORDS.iter().any(|word| text.contains(word)) || holds_a_key(&text)
}

/// The health check that `provider` is, when a draft can hold it: with no
/// header or body, no value of the configuration, and an address without a
/// secret.
fn check_of(provider: &Provider, source: &str) -> Option<Check> {
    let Provider::Native {
        plugin,
        function,
        arguments,
    } = provider
    else {
        return None;
    };
    let url = arguments.get("url")?.as_str()?;
    let held: BTreeMap<_, _> = arguments.iter().collect();
    let text = serde_json::to_string(&held).ok()?;
    let is_a_check = plugin == "tumult-http"
        && function == "check"
        && arguments
            .keys()
            .all(|name| OF_A_CHECK.contains(&name.as_str()))
        && !text.contains("${")
        && secret_in_address(url, "").is_none()
        && !held
            .iter()
            .filter(|(name, _)| **name != "url")
            .any(|(_, value)| looks_like_a_secret(value));
    is_a_check.then(|| Check {
        url: url.to_string(),
        arguments: text,
        source: source.to_string(),
    })
}

/// The targets of the registered definitions in `store`.
///
/// # Errors
///
/// Returns the error of the query.
pub fn registered_targets(
    store: &AnalyticsStore,
    table: &FitTable,
    plugins: &DiscoveryReport,
) -> Result<Registered, AnalyticsError> {
    targets_in(store, table, plugins, &[])
}

/// [`registered_targets`] of the environments `envs`, and of every one when
/// there are none in the list: the newest version of each definition in each
/// environment.
/// A definition of another environment, or one whose environment is not
/// known, is not told of, not even as one that can not be read.
fn targets_in(
    store: &AnalyticsStore,
    table: &FitTable,
    plugins: &DiscoveryReport,
    envs: &[String],
) -> Result<Registered, AnalyticsError> {
    let mut registered = Registered::default();
    // The name that is read, the environments its versions named so far, and
    // whether its newest version could not be read.
    let mut of_name = (String::new(), BTreeSet::new(), false);
    for row in store.query(DEFINITIONS)? {
        let [name, toon] = columns(row);
        if of_name.0 != name {
            of_name = (name.clone(), BTreeSet::new(), false);
        }
        let (_, seen, unreadable) = &mut of_name;
        if *unreadable {
            continue;
        }
        let parsed = tumult_core::engine::parse_experiment(&toon);
        let environment = parsed
            .as_ref()
            .ok()
            .and_then(|experiment| experiment.target.as_ref()?.environment.clone());
        let is_in = |env: &String| envs.contains(env);
        if !envs.is_empty() && !environment.as_ref().is_some_and(is_in) {
            continue;
        }
        // An older version that can not be read is told of no more.
        let first = seen.is_empty();
        if !seen.insert(environment) || (parsed.is_err() && !first) {
            continue;
        }
        *unreadable = parsed.is_err();
        let experiment = match parsed {
            Ok(experiment) => experiment,
            Err(e) => {
                let name = crate::sanitise::lake_value(&name);
                let error = crate::sanitise::lake_value(&e.to_string());
                registered.unreadable.push(format!("{name}: {error}"));
                continue;
            }
        };
        let source = format!("the registered definition {name}");
        let id = format!("def:{name}");
        if let Some(target) = target_of_definition(&id, &experiment, table, plugins, &source) {
            registered.targets.push(target);
        }
    }
    leave_out_other_systems(&mut registered.targets);
    share_how_they_are_reached(&mut registered.targets);
    // Another definition can have given the database.
    registered
        .targets
        .iter_mut()
        .for_each(Target::keep_its_table);
    Ok(registered)
}

fn columns(row: QueryRow) -> [String; 2] {
    let values: Vec<String> = row.into();
    std::array::from_fn(|i| values.get(i).cloned().unwrap_or_default())
}

/// The candidates of the generator for the registered definitions of the
/// lake at `path`, with the bundled plugins: at most `limit`, the most
/// urgent first. Also the names of the definitions it could not read.
///
/// # Errors
///
/// As [`Lake::read`].
pub fn suggest(path: &Path, limit: usize) -> Result<(Generated, Vec<String>), String> {
    let lake = Lake::read(path, &[])?;
    let generated = lake.suggest(limit);
    Ok((generated, lake.registered.unreadable))
}

/// What a person put away: the suggestions from alerts, among the findings that
/// a person accepted. Each has an id of its own, by which a suggestion finds
/// its row.
fn put_away_in(reader: &Reader) -> Result<Vec<PutAway>, StoreError> {
    let accepted = reader.list_risk_suppressions()?.into_iter();
    Ok(accepted
        .map(|row| PutAway {
            suggestion: row.risk_id,
            reason: row.reason,
            actor: row.actor,
            at_ns: row.at_ns,
        })
        .collect())
}

/// The connectors of the daemon that read something now, each with its name
/// and its environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Readers {
    /// Those that read alerts.
    pub alerts: Vec<AlertReader>,
    /// Those that read incidents.
    pub incidents: Vec<AlertReader>,
}

/// What the generator reads of a lake, for the environments of one caller.
#[derive(Debug)]
pub struct Lake {
    path: PathBuf,
    registered: Registered,
    knowledge: Knowledge,
    table: FitTable,
    plugins: DiscoveryReport,
}

impl Lake {
    /// The lake at `path` as one sees it who may see the environments
    /// `envs`, and every one when there are none in the list. Every alert and
    /// every incident with no end counts as open: who reads only the lake does
    /// not know which connectors are set up.
    ///
    /// # Errors
    ///
    /// Returns a message when the lake or the fit table can not be read. It
    /// names no path, so a remote caller learns nothing of the server.
    pub fn read(path: &Path, envs: &[String]) -> Result<Self, String> {
        Self::read_beside(path, envs, None)
    }

    /// [`Lake::read`] for the daemon, which knows the connectors `readers`:
    /// an open alert or incident that no one reads any more leads to no test.
    ///
    /// # Errors
    ///
    /// As [`Lake::read`].
    pub fn read_beside(
        path: &Path,
        envs: &[String],
        readers: Option<&Readers>,
    ) -> Result<Self, String> {
        let read = |e: AnalyticsError| {
            tracing::warn!(
                name: "intelligence.generator.lake_unreadable",
                { error.message = %e },
                "the generator cannot read the lake"
            );
            "the lake cannot be read".to_string()
        };
        let store = AnalyticsStore::open_read_only(path).map_err(read)?;
        let of_alerts = |e: StoreError| read(AnalyticsError::Internal(e.to_string()));
        let reader = Store::at(path).read_only().map_err(of_alerts)?;
        let table =
            FitTable::bundled().map_err(|e| format!("the fit table cannot be read: {e}"))?;
        let plugins = tumult_plugin::discovery::bundled();
        let mut knowledge = Knowledge::read_in(&store, envs).map_err(read)?;
        knowledge.alerts = reader
            .alerts_by_name(envs, readers.map(|all| &*all.alerts))
            .map_err(of_alerts)?;
        knowledge.incidents = reader
            .incidents_by_service(envs, readers.map(|all| &*all.incidents))
            .map_err(of_alerts)?;
        if !(knowledge.alerts.is_empty() && knowledge.incidents.is_empty()) {
            knowledge.put_away = put_away_in(&reader).map_err(of_alerts)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            registered: targets_in(&store, &table, &plugins, envs).map_err(read)?,
            knowledge,
            table,
            plugins,
        })
    }

    /// The definitions that could not be read, with the reason. None for a
    /// caller with environments: such a definition names none.
    #[must_use]
    pub fn unreadable(&self) -> &[String] {
        &self.registered.unreadable
    }

    /// How many targets the definitions name.
    #[must_use]
    pub fn targets(&self) -> usize {
        self.registered.targets.len()
    }

    /// At most `limit` candidates, the most urgent first.
    #[must_use]
    pub fn suggest(&self, limit: usize) -> Generated {
        generate(
            &self.registered.targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            limit,
        )
    }

    /// What the alerts and the incidents of other tools lead to, the newest
    /// first.
    #[must_use]
    pub fn from_alerts(&self) -> AlertSuggestions {
        from_alerts(
            &self.registered.targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
        )
    }

    /// The test of each symptom of `confirmed`, a cause of an incident that was
    /// over at `since_ns`, on each of `services`. A name that is no row of the
    /// table is left out.
    #[must_use]
    pub fn tests_for(
        &self,
        confirmed: &[String],
        services: &[String],
        since_ns: i64,
    ) -> Vec<TestOfCause> {
        from_causes(
            &self.registered.targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            &Confirmed {
                symptoms: confirmed,
                services,
                environment: None,
                since_ns,
            },
        )
    }

    /// The test to run before `service` shows `symptom` in `environment`, where
    /// it is expected to. A run of it that passed in the 30 days before
    /// `now_ns` counts as one. `None` when the table has no such symptom.
    #[must_use]
    pub fn test_of(
        &self,
        symptom: &str,
        service: &str,
        environment: &str,
        now_ns: i64,
    ) -> Option<TestState> {
        let tests = from_causes(
            &self.registered.targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            &Confirmed {
                symptoms: &[symptom.to_string()],
                services: &[service.to_string()],
                environment: Some(environment),
                since_ns: now_ns - LONG_AGO_NS,
            },
        );
        tests.into_iter().next().map(|test| test.state)
    }

    /// The candidates for the target system `system` alone, in any case, the
    /// most urgent first, and the faults that fit it and are not offered.
    /// `None` when no definition names the system.
    #[must_use]
    pub fn suggest_for(&self, system: &str) -> Option<Generated> {
        let targets: Vec<Target> = self
            .registered
            .targets
            .iter()
            .filter(|target| target.label.eq_ignore_ascii_case(system))
            .cloned()
            .collect();
        if targets.is_empty() {
            return None;
        }
        Some(generate(
            &targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            MAX_LIMIT,
        ))
    }

    /// The candidate `id` with `values` set in its fault step, for a draft.
    /// Everyone who sees the environment of a draft may read it, so the draft
    /// is the one that a caller with that environment alone would get. It says
    /// that a run is long ago by the time that this caller sees.
    ///
    /// # Errors
    ///
    /// As [`draft_of`]. A candidate with no such reason gives no draft.
    pub fn draft(
        &self,
        id: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<Candidate, NotDrafted> {
        let of = |lake: &Self| {
            draft_of(
                id,
                values,
                &lake.registered.targets,
                &lake.table,
                &lake.knowledge,
                &lake.plugins,
            )
        };
        let environment = of(self)?.environment.value;
        let mut there = Self::read(&self.path, std::slice::from_ref(&environment))
            .map_err(|why| NotDrafted::Refused(Refusal::new(why, "Try again")))?;
        there.knowledge.as_of_ns = self.knowledge.as_of_ns;
        let mut candidate = match of(&there) {
            Err(NotDrafted::NoSuchCandidate) => {
                return Err(NotDrafted::Refused(Refusal::new(
                    format!(
                        "the reason for it names no environment, and a draft for {environment} \
                         says only what holds there"
                    ),
                    format!("Run it in {environment} once, or write the file"),
                )))
            }
            drafted => drafted?,
        };
        candidate.why = candidate.why.into_iter().map(Fired::for_a_draft).collect();
        Ok(candidate)
    }
}
