//! The field rule of a service holds for the experiment the fill makes,
//! however a name or a placeholder is written.

use std::collections::HashMap;

use tumult_test_utils::EnvGuard;

use super::*;
use crate::engine::{apply_template_vars, flatten_secrets, parse_experiment};
use crate::tool_policy::{PolicyFile, ToolPolicy};
use crate::types::{ConfigValue, SecretValue};

const LISTED: &str = "SOURCES_3C_LISTED";
const VALUE: &str = "listed-value-of-the-server";

/// The secret file in the secret folder that [`listing`] lists in `dir`.
fn secret_file(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("secrets").join("tok")
}

/// A service policy, in a file in `dir`, that lists [`LISTED`] and the
/// folder of [`secret_file`], which holds [`VALUE`].
fn listing(dir: &std::path::Path) -> ToolPolicy {
    use std::os::unix::fs::PermissionsExt;
    let secret = secret_file(dir);
    let folder = secret.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(&secret, VALUE).unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    let file = PolicyFile {
        env_names: vec![LISTED.to_string()],
        secret_sources: vec![folder.display().to_string()],
        ..Default::default()
    };
    let path = dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    ToolPolicy::load(&crate::tool_policy::Reader::Service {
        operator: Some(path),
    })
    .unwrap()
}

/// Each place of `VALUE` in `experiment`: the path, and whether it is a
/// value (a key otherwise).
fn places_of_the_value(experiment: &Experiment) -> Vec<(Vec<String>, bool)> {
    let tree = serde_json::to_value(experiment).unwrap();
    let mut places = Vec::new();
    walk(&tree, &mut Vec::new(), &mut |path, text, is_value| {
        if text.contains(VALUE) {
            places.push((path.to_vec(), is_value));
        }
    });
    places
}

/// What a run of `experiment` as a service fills in: `None` when the
/// service refuses it or the fill stops.
fn filled_as_a_service(experiment: &Experiment, policy: &ToolPolicy) -> Option<Experiment> {
    filled_with(experiment, &HashMap::new(), policy)
}

/// What a run of `experiment` as a service, with the caller values
/// `vars`, fills in: `None` when the service refuses it or the fill stops.
fn filled_with(
    experiment: &Experiment,
    vars: &HashMap<String, String>,
    policy: &ToolPolicy,
) -> Option<Experiment> {
    let read = read_sources(experiment, vars, policy).ok()?;
    apply_template_vars(
        experiment,
        vars,
        &read.config,
        &flatten_secrets(&read.secrets),
    )
    .ok()
}

/// The rule, stated apart from the code that holds it: a value of the
/// server may be only the value of an argument or of an env entry of a
/// step's own provider. A step is an item of `method` or `rollbacks`, a
/// probe of the hypothesis, the probe of a guard, or a control. `path`
/// leads from the root of the experiment as JSON; `is_value` is false for
/// a key.
fn the_rule_allows(path: &[String], is_value: bool) -> bool {
    let number = |part: &String| part.parse::<usize>().is_ok();
    let inside = match path {
        [list, at, provider, rest @ ..]
            if (list == "method" || list == "rollbacks" || list == "controls")
                && number(at)
                && provider == "provider" =>
        {
            rest
        }
        [hypothesis, probes, at, provider, rest @ ..]
            if hypothesis == "steady_state_hypothesis"
                && probes == "probes"
                && number(at)
                && provider == "provider" =>
        {
            rest
        }
        [guards, at, probe, provider, rest @ ..]
            if guards == "guards" && number(at) && probe == "probe" && provider == "provider" =>
        {
            rest
        }
        _ => return false,
    };
    is_value && inside.len() >= 2 && (inside[0] == "arguments" || inside[0] == "env")
}

/// The places where the fill put [`VALUE`] that the rule does not allow.
fn leaks(
    experiment: &Experiment,
    vars: &HashMap<String, String>,
    policy: &ToolPolicy,
) -> Vec<String> {
    let Some(filled) = filled_with(experiment, vars, policy) else {
        return Vec::new();
    };
    places_of_the_value(&filled)
        .into_iter()
        .filter(|(path, is_value)| !the_rule_allows(path, *is_value))
        .map(|(path, is_value)| field_name(&path, is_value))
        .collect()
}

/// An experiment whose configuration `key` and secret `group.secret` read
/// [`LISTED`], with `title` and one native step named `step`.
fn with_names(key: &str, group: &str, secret: &str, title: &str, step: &str) -> Experiment {
    let mut experiment = parse_experiment(
        "title: t\nmethod[1]:\n  - name: s\n    activity_type: action\n    provider:\n      \
         type: native\n      plugin: p\n      function: f\n",
    )
    .unwrap();
    experiment.title = title.to_string();
    experiment.method[0].name = step.to_string();
    experiment.configuration.insert(
        key.to_string(),
        ConfigValue::Env {
            key: LISTED.to_string(),
        },
    );
    experiment.secrets.insert(
        group.to_string(),
        indexmap::IndexMap::from([(
            secret.to_string(),
            SecretValue::Env {
                key: LISTED.to_string(),
            },
        )]),
    );
    experiment
}

#[test]
fn a_name_with_an_escaped_character_puts_no_listed_value_in_a_title_or_a_step_name() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    // Each name holds a character the written form of the experiment
    // escapes, and the placeholder is written as the name reads unescaped.
    let shapes = [
        with_names("a\\\"b", "g", "k", "run ${config.a\"b}", "s"),
        with_names("z", "g", "t\\\\", "run", "step ${secrets.g.t\\}"),
    ];

    let found: Vec<Vec<String>> = shapes
        .iter()
        .map(|shape| leaks(shape, &HashMap::new(), &policy))
        .collect();

    assert_eq!(found, [Vec::<String>::new(), Vec::new()]);
}

#[test]
fn a_name_of_a_configuration_value_or_a_secret_is_plain() {
    let odd = [
        "a\"b", "a\\b", "a$b", "a{b", "a}b", "a b", "a\nb", "a.b", "\u{430}b", "", "1a",
    ];
    for name in odd {
        let quoted = serde_json::to_string(name).unwrap();
        for (where_, line, toon) in [
            (
                "configuration",
                3,
                format!("title: t\nconfiguration:\n  {quoted}:\n    type: inline\n    value: v\nmethod[0]:\n"),
            ),
            (
                "secret group",
                3,
                format!("title: t\nsecrets:\n  {quoted}:\n    k:\n      type: env\n      key: K\nmethod[0]:\n"),
            ),
            (
                "secret",
                4,
                format!("title: t\nsecrets:\n  g:\n    {quoted}:\n      type: env\n      key: K\nmethod[0]:\n"),
            ),
        ] {
            let Err(error) = parse_experiment(&toon) else {
                panic!("{where_} {name:?} was taken");
            };
            let said = error.to_string();
            assert!(said.contains(&format!("on line {line} ")), "{where_} {name:?}: {said}");
        }
    }
    for name in ["zone", "zone_a", "zone-a", "_z", "Z9"] {
        let toon = format!(
            "title: t\nconfiguration:\n  {name}:\n    type: inline\n    value: v\nsecrets:\n  \
             {name}:\n    {name}:\n      type: env\n      key: K\nmethod[0]:\n"
        );
        assert!(parse_experiment(&toon).is_ok(), "{name}");
    }
}

#[test]
fn a_var_name_is_plain_parts_joined_by_dots() {
    let experiment = parse_experiment("title: \"${a}\"\nmethod[0]:\n").unwrap();
    for name in ["a\"", "a b", "a..b", "", "a.", "a\\"] {
        let vars = HashMap::from([
            ("a".to_string(), "v".to_string()),
            (name.to_string(), "v".to_string()),
        ]);
        let none = HashMap::<String, String>::new();
        let error = apply_template_vars(&experiment, &vars, &none, &none).unwrap_err();
        assert!(
            error.to_string().contains("is not a plain name"),
            "{name:?}: {error}"
        );
    }
    let vars = HashMap::from([
        ("a".to_string(), "v".to_string()),
        ("config.zone-a".to_string(), "w".to_string()),
    ]);
    let none = HashMap::<String, String>::new();
    assert!(apply_template_vars(&experiment, &vars, &none, &none).is_ok());
}

/// The texts a placeholder of the listed value is written in.
const WRITTEN: [&str; 6] = [
    "${config.tok}",
    "x ${secrets.vault.tok} y",
    "\\${config.tok}",
    "\"${config.tok}\"",
    "$$ ${config.tok}",
    "a\nb ${secrets.vault.tok}",
];

/// The place of each text and each key of `tree`: the path, and whether
/// it is a key.
fn places(tree: &serde_json::Value) -> Vec<(Vec<String>, bool)> {
    let mut found = Vec::new();
    walk(tree, &mut Vec::new(), &mut |path, _, is_value| {
        found.push((path.to_vec(), !is_value));
    });
    found
}

/// `tree` with `text` at `path`: in place of the string there, or as the
/// key there with the text added.
fn placed(
    tree: &serde_json::Value,
    path: &[String],
    is_key: bool,
    text: &str,
) -> serde_json::Value {
    let mut tree = tree.clone();
    let (last, parents) = path.split_last().unwrap();
    let mut at = &mut tree;
    for part in parents {
        at = match at {
            serde_json::Value::Array(items) => &mut items[part.parse::<usize>().unwrap()],
            serde_json::Value::Object(fields) => fields.get_mut(part).unwrap(),
            _ => unreachable!(),
        };
    }
    match at {
        serde_json::Value::Array(items) => {
            items[last.parse::<usize>().unwrap()] = serde_json::Value::String(text.into());
        }
        serde_json::Value::Object(fields) if is_key => {
            let item = fields.remove(last).unwrap();
            fields.insert(format!("{last}{text}"), item);
        }
        serde_json::Value::Object(fields) => {
            fields.insert(last.clone(), serde_json::Value::String(text.into()));
        }
        _ => unreachable!(),
    }
    tree
}

/// An experiment with every field of the type present: each optional
/// field, each kind of provider in each place a step can be, and free JSON
/// (a tolerance of type exact, a label selector, nested arguments).
fn every_field(secret: &std::path::Path) -> Experiment {
    let native = serde_json::json!({
        "type": "native", "plugin": "p", "function": "f",
        "arguments": {"a": "v", "nested": {"k": "v", "list": ["v"]}},
    });
    let script = serde_json::json!({
        "type": "script", "plugin": "p", "function": "f",
        "arguments": {"a": "v"}, "timeout_s": 1.0,
    });
    let process = serde_json::json!({
        "type": "process", "path": "/bin/true", "arguments": ["v"],
        "env": {"E": "v"}, "timeout_s": 1.0,
    });
    let step = |provider: &serde_json::Value| {
        serde_json::json!({
            "name": "s", "activity_type": "probe", "provider": provider,
            "tolerance": {"type": "exact", "value": {
                "provider": {"arguments": "v", "env": {"E": "v"}},
                "list": ["v", {"k": "v"}],
            }},
            "pause_before_s": 0.0, "pause_after_s": 0.0, "background": false,
            "label_selector": {"app": "v"}, "layer": "grey",
        })
    };
    let steps = serde_json::json!([step(&native), step(&script), step(&process)]);
    let regex = serde_json::json!({
        "name": "r", "activity_type": "probe", "provider": process,
        "tolerance": {"type": "regex", "pattern": "v"},
    });
    let tree = serde_json::json!({
        "version": "v1", "title": "t", "description": "d", "tags": ["v"],
        "kind": "chaos",
        "target": {"system": "v", "technology": "v", "environment": "v",
                   "criticality": "v", "namespace": "v", "version": "v"},
        "nfr": [{"id": "v", "kind": "latency", "metric": "v", "operator": "lte",
                 "threshold": 1.0, "window_s": 1.0, "criticality": "major",
                 "description": "v", "slo": "v"}],
        "rto_target_s": 1.0, "rpo_target_s": 1.0,
        "recovery": {"window_s": 1.0, "interval_s": 1.0},
        "configuration": {"tok": {"type": "env", "key": LISTED},
                          "site": {"type": "inline", "value": "v"}},
        "secrets": {"vault": {"tok": {"type": "env", "key": LISTED},
                              "file": {"type": "file", "path": secret}}},
        "controls": [{"name": "c", "provider": native},
                     {"name": "d", "provider": process}],
        "steady_state_hypothesis": {"title": "v", "probes": steps},
        "guards": [{"name": "g", "probe": step(&process), "min_breaches": 1},
                   {"name": "h", "probe": regex, "min_breaches": 1}],
        "blast_radius": "v", "max_concurrent_faults": 1,
        "method": steps, "rollbacks": steps,
        "estimate": {"expected_outcome": "recovered", "expected_recovery_s": 1.0,
                     "expected_degradation": "minor", "expected_data_loss": false,
                     "confidence": "high", "rationale": "v", "prior_runs": 1},
        "baseline": {"duration_s": 1.0, "warmup_s": 1.0, "interval_s": 1.0,
                     "method": "static", "sigma": 1.0, "confidence": 1.0},
        "load": {"tool": "oha", "script": "v", "vus": 1, "duration_s": 1.0, "max_rps": 1,
                 "thresholds": {"v": 1.0},
                 "profile": {"type": "spike", "peak_vus": 2, "after_s": 1.0,
                             "hold_s": 1.0, "sample_interval_s": 1.0}},
        "regulatory": {"frameworks": ["v"],
                       "requirements": [{"id": "v", "description": "v", "evidence": "v"}],
                       "tester": {"name": "v", "kind": "internal"}, "scenarios": ["v"]},
    });
    serde_json::from_value(tree).expect("every field of the type")
}

/// The experiments made from a seed, and the placements left out.
struct Placements {
    made: Vec<Experiment>,
    /// Left out because the place takes no text at all: a plain `x` there
    /// is not of the type either, as for a word of an enum.
    of_the_place: usize,
    /// Left out though a plain text fits the place: each is a place the
    /// property does not reach, so the test names it.
    unexpected: Vec<String>,
}

/// Each experiment made from `seed` with one of [`WRITTEN`] at one place:
/// in place of each text and added to each key, one at a time. A made
/// experiment that is no longer of the type is left out, and counted.
fn each_placement(seed: &Experiment) -> Placements {
    let tree = serde_json::to_value(seed).unwrap();
    let mut placements = Placements {
        made: Vec::new(),
        of_the_place: 0,
        unexpected: Vec::new(),
    };
    for (at, is_key) in places(&tree) {
        let plain_fits =
            serde_json::from_value::<Experiment>(placed(&tree, &at, is_key, "x")).is_ok();
        for text in WRITTEN {
            match serde_json::from_value::<Experiment>(placed(&tree, &at, is_key, text)) {
                Ok(experiment) => placements.made.push(experiment),
                Err(_) if !plain_fits => placements.of_the_place += 1,
                Err(error) => placements
                    .unexpected
                    .push(format!("{} {text:?}: {error}", field_name(&at, !is_key))),
            }
        }
    }
    placements
}

/// The leaks of the fill of each of `experiments` as a service, with the
/// caller values `vars`.
fn leaks_of(
    experiments: &[Experiment],
    vars: &HashMap<String, String>,
    policy: &ToolPolicy,
    name: &str,
) -> (usize, Vec<String>) {
    let mut filled = 0;
    let mut found = Vec::new();
    for experiment in experiments {
        if filled_with(experiment, vars, policy).is_some() {
            filled += 1;
        }
        for leak in leaks(experiment, vars, policy) {
            found.push(format!("{name}: {leak}"));
        }
    }
    (filled, found)
}

#[test]
fn a_listed_value_lands_only_in_a_step_value_wherever_its_placeholder_is_written() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let none = HashMap::new();
    let mut with_caller = every_field(&secret_file(dir.path()));
    with_caller.description = Some("d ${who}".into());
    let caller = HashMap::from([("who".to_string(), "a-value-of-the-caller".to_string())]);
    let mut seeds = vec![
        (
            "every field".to_string(),
            every_field(&secret_file(dir.path())),
            &none,
        ),
        (
            "every field with a caller value".to_string(),
            with_caller,
            &caller,
        ),
    ];
    for entry in std::fs::read_dir(examples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "toon") {
            continue;
        }
        let mut seed = parse_experiment(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        seed.configuration
            .insert("tok".into(), ConfigValue::Env { key: LISTED.into() });
        seed.secrets.insert(
            "vault".into(),
            indexmap::IndexMap::from([(
                "tok".to_string(),
                SecretValue::Env { key: LISTED.into() },
            )]),
        );
        seeds.push((path.display().to_string(), seed, &none));
    }
    let mut tried = 0;
    let mut filled = 0;
    let mut of_the_place = 0;
    let mut unexpected = Vec::new();
    let mut found = Vec::new();
    for (name, seed, vars) in &seeds {
        let placements = each_placement(seed);
        tried += placements.made.len();
        of_the_place += placements.of_the_place;
        unexpected.extend(
            placements
                .unexpected
                .iter()
                .map(|drop| format!("{name}: {drop}")),
        );
        let (filled_here, leaks_here) = leaks_of(&placements.made, vars, &policy, name);
        filled += filled_here;
        found.extend(leaks_here);
    }

    assert!(
        unexpected.is_empty(),
        "{} placements left out though a text fits there:\n{}",
        unexpected.len(),
        unexpected.join("\n")
    );
    assert!(of_the_place > 0, "no placement was left out for its place");
    assert!(tried > 1000, "only {tried} experiments were made");
    assert!(filled > 100, "only {filled} experiments were filled");
    assert!(
        found.is_empty(),
        "{} leaks:\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn every_step_value_of_every_kind_of_step_takes_a_listed_value() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let seed = every_field(&secret_file(dir.path()));
    let tree = serde_json::to_value(&seed).unwrap();
    let mut allowed = 0;
    for (at, is_key) in places(&tree) {
        if !the_rule_allows(&at, !is_key) {
            continue;
        }
        let made: Experiment =
            serde_json::from_value(placed(&tree, &at, is_key, "${config.tok}")).unwrap();
        allowed += 1;

        assert!(
            filled_as_a_service(&made, &policy).is_some(),
            "{}",
            field_name(&at, !is_key)
        );
    }
    // Each value of the arguments and env of: a native, a script and a
    // process step in the method, the rollbacks and the hypothesis (6
    // each), a native and a process control (5), two process guards (4).
    assert_eq!(allowed, 27);
}

#[test]
fn free_json_outside_a_step_value_takes_no_listed_value() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let seed = every_field(&secret_file(dir.path()));
    let mut shapes = Vec::new();
    for at in 0..3 {
        let mut shape = seed.clone();
        shape.method[at].tolerance = Some(crate::types::Tolerance::Exact {
            value: serde_json::json!({"provider": {"arguments": "${config.tok}"}}),
        });
        shapes.push(shape);
        let mut shape = seed.clone();
        shape.method[at].label_selector = Some(HashMap::from([(
            "app".to_string(),
            "${config.tok}".to_string(),
        )]));
        shapes.push(shape);
    }
    let mut shape = seed.clone();
    if let crate::types::Provider::Native { arguments, .. } = &mut shape.method[0].provider {
        arguments.insert("nested".into(), serde_json::json!({"${config.tok}": "v"}));
    }
    shapes.push(shape);
    let mut shape = seed.clone();
    if let Some(load) = &mut shape.load {
        load.thresholds.insert("${config.tok}".into(), 1.0);
    }
    shapes.push(shape);

    for shape in &shapes {
        let refused = misplaced(shape, &HashMap::<String, String>::new());

        assert!(!refused.is_empty(), "{:?}", serde_json::to_string(shape));
    }
    let mut nested_value = seed.clone();
    if let crate::types::Provider::Native { arguments, .. } = &mut nested_value.method[0].provider {
        arguments.insert("nested".into(), serde_json::json!({"k": ["${config.tok}"]}));
    }
    assert!(filled_as_a_service(&nested_value, &policy).is_some());
}

#[test]
fn a_fill_the_judge_can_not_read_is_refused() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let experiment = with_names("tok", "g", "k", "t", "s");

    assert!(read_sources(&experiment, &HashMap::<String, String>::new(), &policy).is_ok());
    let unread = super::refused_fill(&EngineError::ParseError("x".into()));
    assert_eq!(unread, Some(RefusedSource::Unchecked));
    assert!(RefusedSource::Unchecked
        .to_string()
        .contains("cannot be checked"));
}

/// Each field of `activity` is set. A field added to [`Activity`] or to a
/// kind of provider stops this from building until it is set here and in
/// [`every_field`].
fn sets_every_field_of_a_step(activity: &Activity) -> bool {
    let Activity {
        name: _,
        activity_type: _,
        provider,
        tolerance,
        pause_before_s,
        pause_after_s,
        background: _,
        label_selector,
        layer,
    } = activity;
    sets_every_field_of_a_provider(provider)
        && tolerance.is_some()
        && pause_before_s.is_some()
        && pause_after_s.is_some()
        && label_selector.is_some()
        && layer.is_some()
}

/// Each field of `provider` is set.
fn sets_every_field_of_a_provider(provider: &Provider) -> bool {
    match provider {
        Provider::Native {
            plugin: _,
            function: _,
            arguments,
        } => !arguments.is_empty(),
        Provider::Script {
            plugin: _,
            function: _,
            arguments,
            timeout_s,
        } => !arguments.is_empty() && timeout_s.is_some(),
        Provider::Process {
            path: _,
            arguments,
            env,
            timeout_s,
        } => !arguments.is_empty() && !env.is_empty() && timeout_s.is_some(),
    }
}

#[test]
fn every_field_sets_each_field_of_each_type_under_an_experiment() {
    use crate::types::{
        Control, ExperimentTarget, Guard, Hypothesis, NfrObjective, RecoveryConfig, Tolerance,
    };
    let dir = tempfile::tempdir().unwrap();
    let experiment = every_field(&secret_file(dir.path()));
    // No `..` in a pattern below: a new field of a type stops the build.
    let Experiment {
        version: _,
        title: _,
        description,
        tags,
        kind: _,
        target,
        nfr,
        rto_target_s,
        rpo_target_s,
        recovery,
        configuration,
        secrets,
        controls,
        steady_state_hypothesis,
        guards,
        blast_radius,
        max_concurrent_faults,
        method,
        rollbacks,
        rollbacks_only_after_method: _,
        estimate: _,
        baseline: _,
        load: _,
        regulatory: _,
    } = &experiment;
    assert!(description.is_some() && !tags.is_empty());
    assert!(rto_target_s.is_some() && rpo_target_s.is_some());
    assert!(blast_radius.is_some() && max_concurrent_faults.is_some());
    let Some(ExperimentTarget {
        system: _,
        technology,
        environment,
        criticality,
        namespace,
        version,
    }) = target
    else {
        panic!("no target");
    };
    assert!(technology.is_some() && environment.is_some() && criticality.is_some());
    assert!(namespace.is_some() && version.is_some());
    let [NfrObjective {
        id: _,
        kind: _,
        metric: _,
        operator: _,
        threshold: _,
        window_s,
        criticality: _,
        description,
        slo,
    }] = nfr.as_slice()
    else {
        panic!("not one objective");
    };
    assert!(window_s.is_some() && description.is_some() && slo.is_some());
    let Some(RecoveryConfig {
        window_s: _,
        interval_s: _,
    }) = recovery
    else {
        panic!("no recovery");
    };
    let config_kinds: Vec<bool> = configuration
        .values()
        .map(|value| match value {
            ConfigValue::Env { key: _ } => true,
            ConfigValue::Inline { value: _ } => false,
        })
        .collect();
    assert!(config_kinds.contains(&true) && config_kinds.contains(&false));
    let secret_kinds: Vec<bool> = secrets
        .values()
        .flat_map(|group| group.values())
        .map(|value| match value {
            SecretValue::Env { key: _ } => true,
            SecretValue::File { path: _ } => false,
        })
        .collect();
    assert!(secret_kinds.contains(&true) && secret_kinds.contains(&false));
    for Control { name: _, provider } in controls {
        assert!(sets_every_field_of_a_provider(provider));
    }
    let Some(Hypothesis { title: _, probes }) = steady_state_hypothesis else {
        panic!("no hypothesis");
    };
    let kinds = |steps: &[Activity]| {
        steps.iter().all(sets_every_field_of_a_step)
            && steps
                .iter()
                .any(|step| matches!(step.provider, Provider::Native { .. }))
            && steps
                .iter()
                .any(|step| matches!(step.provider, Provider::Script { .. }))
            && steps
                .iter()
                .any(|step| matches!(step.provider, Provider::Process { .. }))
    };
    assert!(kinds(probes) && kinds(method) && kinds(rollbacks));
    let tolerances: Vec<&Tolerance> = guards
        .iter()
        .map(
            |Guard {
                 name: _,
                 probe,
                 min_breaches: _,
                 back_within_s: _,
             }| probe.tolerance.as_ref().unwrap(),
        )
        .collect();
    let each_tolerance = |tolerance: &Tolerance| match tolerance {
        Tolerance::Exact { value: _ } | Tolerance::Regex { pattern: _ } => true,
        Tolerance::Range { from: _, to: _ } | Tolerance::Number => false,
    };
    assert!(tolerances.iter().any(|tolerance| each_tolerance(tolerance)));
    sets_every_field_of_the_plans(&experiment);
}

/// Each field of the estimate, the baseline, the load and the regulatory
/// mapping of [`every_field`] is set. No `..` in a pattern: a new field
/// stops the build.
fn sets_every_field_of_the_plans(experiment: &Experiment) {
    use crate::types::{
        BaselineConfig, Estimate, LoadConfig, LoadProfile, RegulatoryMapping,
        RegulatoryRequirement, Tester,
    };
    let (estimate, baseline, load, regulatory) = (
        &experiment.estimate,
        &experiment.baseline,
        &experiment.load,
        &experiment.regulatory,
    );
    let Some(Estimate {
        expected_outcome: _,
        expected_recovery_s,
        expected_degradation,
        expected_data_loss,
        confidence,
        rationale,
        prior_runs,
    }) = estimate
    else {
        panic!("no estimate");
    };
    assert!(expected_recovery_s.is_some() && expected_degradation.is_some());
    assert!(expected_data_loss.is_some() && confidence.is_some());
    assert!(rationale.is_some() && prior_runs.is_some());
    let Some(BaselineConfig {
        duration_s: _,
        warmup_s,
        interval_s: _,
        method: _,
        sigma,
        confidence,
    }) = baseline
    else {
        panic!("no baseline");
    };
    assert!(warmup_s.is_some() && sigma.is_some() && confidence.is_some());
    let Some(LoadConfig {
        tool: _,
        script: _,
        vus,
        duration_s,
        thresholds,
        profile,
        max_rps,
    }) = load
    else {
        panic!("no load");
    };
    assert!(vus.is_some() && duration_s.is_some() && !thresholds.is_empty());
    assert!(max_rps.is_some());
    let Some(LoadProfile::Spike {
        peak_vus: _,
        after_s: _,
        hold_s: _,
        sample_interval_s,
    }) = profile
    else {
        panic!("no spike");
    };
    assert!(sample_interval_s.is_some());
    let Some(RegulatoryMapping {
        frameworks,
        requirements,
        tester,
        scenarios,
    }) = regulatory
    else {
        panic!("no regulatory mapping");
    };
    assert!(!frameworks.is_empty() && !scenarios.is_empty());
    let [RegulatoryRequirement {
        id: _,
        description: _,
        evidence: _,
    }] = requirements.as_slice()
    else {
        panic!("not one requirement");
    };
    let Some(Tester { name: _, kind: _ }) = tester else {
        panic!("no tester");
    };
}
