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

/// A service policy, in a file in `dir`, that lists [`LISTED`].
fn listing(dir: &std::path::Path) -> ToolPolicy {
    use std::os::unix::fs::PermissionsExt;
    let file = PolicyFile {
        env_names: vec![LISTED.to_string()],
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
    let read = read_sources(experiment, &HashMap::<String, String>::new(), policy).ok()?;
    apply_template_vars(
        experiment,
        &HashMap::<String, String>::new(),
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
fn leaks(experiment: &Experiment, policy: &ToolPolicy) -> Vec<String> {
    let Some(filled) = filled_as_a_service(experiment, policy) else {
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

    let found: Vec<Vec<String>> = shapes.iter().map(|shape| leaks(shape, &policy)).collect();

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
fn every_field() -> Experiment {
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
            "label_selector": {"app": "v"},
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
        "secrets": {"vault": {"tok": {"type": "env", "key": LISTED}}},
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
        "load": {"tool": "oha", "script": "v", "vus": 1, "duration_s": 1.0,
                 "thresholds": {"v": 1.0},
                 "profile": {"type": "spike", "peak_vus": 2, "after_s": 1.0,
                             "hold_s": 1.0, "sample_interval_s": 1.0}},
        "regulatory": {"frameworks": ["v"],
                       "requirements": [{"id": "v", "description": "v", "evidence": "v"}],
                       "tester": {"name": "v", "kind": "internal"}, "scenarios": ["v"]},
    });
    serde_json::from_value(tree).expect("every field of the type")
}

/// Each experiment made from `seed` with one of [`WRITTEN`] at one place:
/// in place of each text and added to each key, one at a time. A made
/// experiment that is no longer of the type is left out.
fn each_placement(seed: &Experiment) -> Vec<Experiment> {
    let tree = serde_json::to_value(seed).unwrap();
    let mut made = Vec::new();
    for (at, is_key) in places(&tree) {
        for text in WRITTEN {
            if let Ok(experiment) =
                serde_json::from_value::<Experiment>(placed(&tree, &at, is_key, text))
            {
                made.push(experiment);
            }
        }
    }
    made
}

/// The leaks of the fill of each of `experiments` as a service.
fn leaks_of(experiments: &[Experiment], policy: &ToolPolicy, name: &str) -> (usize, Vec<String>) {
    let mut filled = 0;
    let mut found = Vec::new();
    for experiment in experiments {
        if filled_as_a_service(experiment, policy).is_some() {
            filled += 1;
        }
        for leak in leaks(experiment, policy) {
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
    let mut seeds = vec![("every field".to_string(), every_field())];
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
        seeds.push((path.display().to_string(), seed));
    }
    let mut tried = 0;
    let mut filled = 0;
    let mut found = Vec::new();
    for (name, seed) in &seeds {
        let made = each_placement(seed);
        tried += made.len();
        let (filled_here, leaks_here) = leaks_of(&made, &policy, name);
        filled += filled_here;
        found.extend(leaks_here);
    }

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
    let seed = every_field();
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
    let seed = every_field();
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
        .contains("can not be checked"));
}
