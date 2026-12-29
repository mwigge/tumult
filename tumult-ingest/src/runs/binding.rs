//! What an approval binds: the plan, its environment, its target and the
//! tools it uses, each with its digest.
//!
//! The request of a run stores the binding. It is read again when a person
//! approves the run or breaks the glass, and once more when the worker
//! starts it, with the executor that runs the steps. When any of it
//! changed, the run does not start: its approval is void, the request binds
//! what the plan and the tools are now, and the run waits for a new
//! approval.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;
use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::PlanRefusal;
use tumult_core::types::Experiment;
use tumult_lake::{approval_pin, BoundTo, CanonicalPin, NewBinding, Reader};

use super::judge::{safe_error, Refusal};
use super::queue::{prepare_run, RunRequest};
use super::Shared;
use crate::execution_policy::{execution_hash, RunToJudge};

/// The tools of a plan, by name, each with its digest.
pub type Tools = BTreeMap<String, String>;

/// What the approval of a run binds, as the plan and the tools are now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Binding {
    /// The pin over the definition, its values, the environment, the target
    /// and the tools.
    pub(super) pin: String,
    pub(super) tools: Tools,
    /// The private fingerprint of the resolved plan. It never leaves the
    /// daemon.
    pub(super) execution_hash: String,
}

/// The pin of `request` with `tools`; `None` gives the pin of a request
/// stored before schema v36.
fn pin_of(request: &RunRequest, tools: Option<&Tools>) -> String {
    let params: BTreeMap<String, String> = request.vars.clone().into_iter().collect();
    approval_pin(&CanonicalPin {
        definition_toon: &request.definition_toon,
        params: &params,
        env: &request.env,
        target: request.target.as_deref(),
        tools,
    })
}

/// What changed since a request was bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    /// One entry in plain words for each, and none when the approval binds
    /// what is there now.
    pub words: Vec<String>,
    /// Nothing but files that `process` arguments name.
    pub files_only: bool,
}

impl Binding {
    /// The binding of `request`, whose resolved plan is `experiment` with
    /// the values `injected`, and whose steps `executor` runs.
    ///
    /// # Errors
    /// Returns the refusal when the tools of the plan can not be known.
    pub(super) fn of(
        request: &RunRequest,
        experiment: &Experiment,
        injected: &HashMap<String, String>,
        executor: &dyn ActivityExecutor,
    ) -> Result<Self, PlanRefusal> {
        let tools = executor.tools_of(experiment)?;
        Ok(Self {
            pin: pin_of(request, Some(&tools)),
            execution_hash: execution_hash(experiment, injected).map_err(PlanRefusal::NotTaken)?,
            tools,
        })
    }

    /// What changed since the stored approval request `stored`, whose run
    /// has the private fingerprint `stored_hash`. The words name a tool and
    /// never a value; the file of a `process` argument is named by the
    /// argument as the experiment `written` has it. A request stored before
    /// schema v36 knows no tools, so no tool of it changed.
    pub(super) fn changes(
        &self,
        request: &RunRequest,
        stored: &Value,
        stored_hash: Option<&str>,
        written: &Experiment,
    ) -> Changes {
        let bound = stored_tools(stored);
        let files = tumult_core::tool_policy::file_arguments(written);
        let mut changed = Vec::new();
        if stored["pin_hash"].as_str() != Some(&pin_of(request, bound.as_ref())) {
            changed.push("the plan".to_string());
        } else if stored_hash != Some(&self.execution_hash) {
            changed.push("a configuration or secret value of the plan".to_string());
        }
        let mut files_only = changed.is_empty();
        if let Some(bound) = bound {
            for name in names_that_changed(&bound, &self.tools) {
                files_only &= files.contains_key(name);
                let words = files.get(name).cloned();
                changed.push(words.unwrap_or_else(|| in_plain_words(name)));
            }
        }
        Changes {
            words: changed,
            files_only,
        }
    }
}

/// Whether the package `name` asks for no new approval: it is there by `now`,
/// or `bound` holds it for the same package manager, perhaps for more tools.
fn installs_no_more(bound: &Tools, now: &Tools, name: &str) -> bool {
    let manager = |how: &String| how.split(' ').next().map(str::to_string);
    name.starts_with("package ")
        && bound.contains_key(name)
        && now
            .get(name)
            .is_none_or(|now| bound.get(name).and_then(manager) == manager(now))
}

/// The tools of `bound` and of `now` that are not the same.
fn names_that_changed<'a>(bound: &'a Tools, now: &'a Tools) -> Vec<&'a String> {
    let named: std::collections::BTreeSet<&String> = bound.keys().chain(now.keys()).collect();
    named
        .into_iter()
        .filter(|name| bound.get(*name) != now.get(*name) && !installs_no_more(bound, now, name))
        .collect()
}

/// The tool `name` of an approval, in words that hold no value.
fn in_plain_words(name: &str) -> String {
    match name.strip_prefix("package ") {
        Some(package) => format!("the package {package} to install"),
        None => format!("the tool {name}"),
    }
}

/// Why a test that was allowed with the tools `bound` waits for a person, now
/// that it has the tools `now`: `None` when they can not be known. Empty when
/// it has the same.
pub(crate) fn changed_tools(bound: &Tools, now: Option<&Tools>) -> Vec<String> {
    let Some(now) = now else {
        return vec!["the tools of the test cannot be read".into()];
    };
    names_that_changed(bound, now)
        .into_iter()
        .map(|name| {
            let tool = in_plain_words(name);
            format!("{tool} changed since an admin allowed the test. Read it, then allow it again")
        })
        .collect()
}

/// The tools the stored approval request `stored` binds, or `None` for one
/// stored before schema v36.
pub(super) fn stored_tools(stored: &Value) -> Option<Tools> {
    let tools = stored["tools"].as_object()?;
    Some(
        tools
            .iter()
            .map(|(name, digest)| {
                let digest = digest.as_str().unwrap_or_default();
                (name.clone(), digest.to_string())
            })
            .collect(),
    )
}

/// `changed` as one sentence part: `the plan and the tool x changed`.
fn in_words(changed: &[String]) -> String {
    match changed {
        [one] => format!("{one} changed"),
        [first @ .., last] => format!("{} and {last} changed", first.join(", ")),
        [] => "nothing changed".into(),
    }
}

/// Who saw that a request no longer binds what is there.
pub(super) enum SeenBy {
    /// The worker, before the first step of the run.
    Worker,
    /// The person who releases the run.
    Person(Option<String>),
}

/// The new binding of the run of the stored request `stored`, for the
/// change that `by` saw. The tier never gets lower than the one the run was
/// asked for with.
pub(super) fn rebinding(
    shared: &Shared,
    request: &RunRequest,
    plan: (&Experiment, &HashMap<String, String>),
    stored: &Value,
    now: Binding,
    changed: &Changes,
    by: SeenBy,
) -> Result<NewBinding, String> {
    let (experiment, injected) = plan;
    let run = RunToJudge {
        plan: experiment,
        injected,
        env: &request.env,
        target: request.target.as_deref(),
    };
    let tier = shared.judge(run, false)?.tier;
    let text = |key: &str| stored[key].as_str().unwrap_or_default().to_string();
    let old = bound_to(stored);
    let (event, actor, by_the_worker) = match by {
        SeenBy::Worker => ("approval_voided", None, true),
        SeenBy::Person(actor) => ("request_changed", actor, false),
    };
    let mut rebind = NewBinding {
        run_id: text("run_id"),
        detail: String::new(),
        old,
        by_the_worker,
        tier: tier.as_str().max(text("tier").as_str()).to_string(),
        pin_hash: now.pin,
        tools: now.tools,
        execution_hash: now.execution_hash,
        event,
        actor,
    };
    let why = format!("{} since the request", in_words(&changed.words));
    rebind.detail = rebind.voided_for(&why);
    Ok(rebind)
}

/// What a person who releases a waiting run finds when the binding of its
/// request is read again.
#[derive(Debug)]
pub enum Reread {
    /// The run could not start: these rules refuse its plan now.
    Refused(Vec<Refusal>),
    /// The request binds what is there now, under the pin `pin`.
    Same { pin: String },
    /// The request was stored before schema v36: it binds the plan, and
    /// gets the tools of now with the approval.
    WithoutTools { pin: String, tools: Tools },
    /// Something changed: the request has to be bound again
    /// ([`tumult_lake::Writer::bind_again`]) and released anew. Break-glass
    /// binds files that changed ([`Changes::files_only`]) and goes on.
    Changed {
        changed: Changes,
        rebind: Box<NewBinding>,
    },
}

impl Reread {
    /// The refusal of a release for what `changed`, in plain words.
    #[must_use]
    pub fn refusal(changed: &Changes) -> String {
        let why = if changed.files_only {
            ". A file that keeps changing cannot be approved: let the program open it itself, \
             or name a file that stands still"
        } else {
            ""
        };
        format!(
            "{} since this run was asked for, so nothing was approved and no step ran. The run \
             waits for a new approval: read it as it is now, then approve it{why}",
            in_words(&changed.words)
        )
    }
}

impl super::RunQueue {
    /// Read the binding of the waiting run `run_id` again: its plan, its
    /// configuration and secrets, and its tools. `actor` is who releases
    /// it. This reads only.
    ///
    /// # Errors
    /// Returns why the plan or its tools can not be read now, in fixed words
    /// that hold no value of the host.
    pub fn read_binding_again(
        &self,
        reader: &Reader,
        run_id: &str,
        actor: Option<&str>,
    ) -> Result<Reread, String> {
        let shared = &self.shared;
        let (request, stored) = stored_request(reader, run_id)?;
        let (experiment, injected) =
            prepare_run(&request.definition_toon, &request.vars, &shared.sources)
                .map_err(safe_error)?;
        // A plan that can not start is not approved. What changed is told
        // once the plan may run again.
        let written = tumult_core::engine::parse_experiment(&request.definition_toon)
            .map_err(|_| "the definition cannot be read".to_string())?;
        let (refusals, _) = self.judge_plan(
            &request.definition_toon,
            &request.vars,
            &written,
            &experiment,
            Some(&request.env),
        );
        if !refusals.is_empty() {
            return Ok(Reread::Refused(refusals));
        }
        let executor = shared.executor_in(Some(&request.env));
        let now = Binding::of(&request, &experiment, &injected, executor.as_ref())
            .map_err(|refusal| refusal.to_string())?;
        let stored_hash = reader
            .run_execution_hash(run_id)
            .map_err(|e| e.to_string())?;
        let changed = now.changes(&request, &stored, stored_hash.as_deref(), &written);
        if !changed.words.is_empty() {
            let rebind = rebinding(
                shared,
                &request,
                (&experiment, &injected),
                &stored,
                now,
                &changed,
                SeenBy::Person(actor.map(str::to_string)),
            )?;
            return Ok(Reread::Changed {
                changed,
                rebind: Box::new(rebind),
            });
        }
        if stored["tools"].is_null() {
            return Ok(Reread::WithoutTools {
                pin: now.pin,
                tools: now.tools,
            });
        }
        // Fewer packages change nothing, and the request keeps its pin.
        let pin = stored["pin_hash"].as_str().unwrap_or(&now.pin);
        Ok(Reread::Same {
            pin: pin.to_string(),
        })
    }
}

/// What the stored approval request `stored` binds: its pin and the number
/// of its binding.
pub(super) fn bound_to(stored: &Value) -> BoundTo {
    BoundTo {
        pin: stored["pin_hash"].as_str().unwrap_or_default().to_string(),
        binding: stored["binding"].as_i64().unwrap_or_default(),
    }
}

/// The run `run_id` as it was asked for, from its stored rows, and its
/// approval request.
pub(super) fn stored_request(reader: &Reader, run_id: &str) -> Result<(RunRequest, Value), String> {
    let run = reader
        .run_get(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "the run is missing".to_string())?;
    let stored = reader
        .approval_request(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no approval request".to_string())?;
    let definition = reader
        .registry_definition(run["registry_id"].as_str().unwrap_or_default())
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "registry row missing".to_string())?;
    let vars = run["params_json"]
        .as_object()
        .map(|params| {
            params
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let request = RunRequest {
        registry_id: definition.id,
        definition_toon: definition.definition_toon,
        vars,
        // A request without one is refused when its plan is classed.
        env: stored["env"].as_str().unwrap_or_default().to_string(),
        env_stated: true,
        target: stored["target"].as_str().map(str::to_string),
    };
    Ok((request, stored))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> RunRequest {
        RunRequest {
            registry_id: "reg-1".into(),
            definition_toon: "title: x".into(),
            vars: HashMap::new(),
            env: "dev".into(),
            env_stated: true,
            target: None,
        }
    }

    fn tools(named: &[(&str, &str)]) -> Tools {
        named
            .iter()
            .map(|(name, digest)| ((*name).to_string(), (*digest).to_string()))
            .collect()
    }

    fn now(named: &[(&str, &str)]) -> Binding {
        let tools = tools(named);
        Binding {
            pin: pin_of(&request(), Some(&tools)),
            tools,
            execution_hash: "hash".into(),
        }
    }

    fn stored(named: &[(&str, &str)]) -> Value {
        let tools = tools(named);
        json!({"pin_hash": pin_of(&request(), Some(&tools)), "tools": tools})
    }

    #[test]
    fn each_tool_that_changed_came_or_went_is_named_once() {
        let was = stored(&[("a", "1"), ("b", "1"), ("c", "1")]);
        let is = now(&[("a", "1"), ("b", "2"), ("d", "1"), ("package e", "1")]);

        let changed = is
            .changes(&request(), &was, Some("hash"), &Experiment::default())
            .words;

        assert_eq!(
            changed,
            [
                "the tool b",
                "the tool c",
                "the tool d",
                "the package e to install"
            ]
        );
        assert_eq!(
            in_words(&changed),
            "the tool b, the tool c, the tool d and the package e to install changed"
        );
    }

    #[test]
    fn a_refused_release_says_what_changed_and_what_to_do() {
        let refusal = |files_only| {
            Reread::refusal(&Changes {
                words: vec!["the tool b".into()],
                files_only,
            })
        };

        let tool = refusal(false);
        assert!(
            tool.starts_with("the tool b changed since this run was asked for"),
            "{tool}"
        );
        assert!(tool.ends_with("then approve it"), "{tool}");
        let file = refusal(true);
        assert!(file.starts_with(&tool), "{file}");
        assert!(file.ends_with("name a file that stands still"), "{file}");
    }

    /// Less to install, or the same package for other tools, is what was
    /// approved. Another package or another package manager is not.
    #[test]
    fn fewer_packages_change_nothing_and_another_one_does() {
        let how = "apt installs it before the first step, for a, b";
        let was = stored(&[("tool", "1"), ("package x", how), ("package y", how)]);
        let changes = |named: &[(&str, &str)]| {
            now(named)
                .changes(&request(), &was, Some("hash"), &Experiment::default())
                .words
        };
        for fewer in [
            &[("tool", "1")][..],
            &[("tool", "1"), ("package y", how)],
            &[("tool", "1"), ("package y", "apt installs it, for b")],
        ] {
            assert_eq!(changes(fewer), Vec::<String>::new(), "{fewer:?}");
        }
        assert_eq!(
            changes(&[("tool", "1"), ("package z", how)]),
            ["the package z to install"]
        );
        assert_eq!(
            changes(&[("tool", "1"), ("package x", "dnf installs it, for a")]),
            ["the package x to install"]
        );
        assert_eq!(changes(&[("package x", how)]), ["the tool tool"]);
    }

    #[test]
    fn a_request_binds_its_plan_its_environment_and_its_target() {
        let was = stored(&[]);
        assert!(now(&[])
            .changes(&request(), &was, Some("hash"), &Experiment::default())
            .words
            .is_empty());
        for other in [
            RunRequest {
                definition_toon: "title: y".into(),
                ..request()
            },
            RunRequest {
                vars: HashMap::from([("host".into(), "db-1".into())]),
                ..request()
            },
            RunRequest {
                env: "prod".into(),
                ..request()
            },
            RunRequest {
                target: Some("orders".into()),
                ..request()
            },
        ] {
            let changed = now(&[])
                .changes(&other, &was, Some("hash"), &Experiment::default())
                .words;
            assert_eq!(changed, ["the plan"]);
        }
    }

    #[test]
    fn a_changed_value_of_the_host_is_named_without_the_value() {
        let was = stored(&[]);
        for hash in [Some("other"), None] {
            assert_eq!(
                now(&[])
                    .changes(&request(), &was, hash, &Experiment::default())
                    .words,
                ["a configuration or secret value of the plan"]
            );
        }
    }

    #[test]
    fn a_request_of_an_older_version_binds_its_plan_and_no_tool() {
        let was = json!({"pin_hash": pin_of(&request(), None), "tools": null});
        let is = now(&[("a", "1")]);
        assert!(is
            .changes(&request(), &was, Some("hash"), &Experiment::default())
            .words
            .is_empty());
        let other = json!({"pin_hash": "0".repeat(64), "tools": null});
        assert_eq!(
            is.changes(&request(), &other, Some("hash"), &Experiment::default())
                .words,
            ["the plan"]
        );
    }

    /// Break-glass goes on only when nothing else changed.
    #[test]
    fn a_changed_file_next_to_another_change_is_not_a_change_of_files_only() {
        let written = tumult_core::engine::parse_experiment(
            "title: x\nmethod[1]:\n  - name: look\n    activity_type: action\n    provider:\n      \
             type: process\n      path: sh\n      arguments[1]: a.log\n",
        )
        .unwrap();
        let file = "file 1 of method step 1";
        let was = stored(&[(file, "1"), ("a", "1")]);
        let changes = |named: &[(&str, &str)], hash: &str| {
            now(named).changes(&request(), &was, Some(hash), &written)
        };

        let alone = changes(&[(file, "2"), ("a", "1")], "hash");
        assert_eq!(
            alone.words,
            ["the file of the argument 'a.log' of step 'look'"]
        );
        assert!(alone.files_only);
        assert!(!changes(&[(file, "2"), ("a", "1")], "other").files_only);
        assert!(!changes(&[(file, "2"), ("a", "2")], "hash").files_only);
        assert!(
            changes(&[("a", "1")], "hash").files_only,
            "the file is gone"
        );
    }
}
