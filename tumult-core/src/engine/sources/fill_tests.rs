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
    let read = read_sources(
        experiment,
        &HashMap::<String, String>::new(),
        Seat::Service(policy),
    )
    .ok()?;
    apply_template_vars(
        experiment,
        &HashMap::<String, String>::new(),
        &read.config,
        &flatten_secrets(&read.secrets),
    )
    .ok()
}

/// The places outside a step value where the fill put [`VALUE`].
fn leaks(experiment: &Experiment, policy: &ToolPolicy) -> Vec<String> {
    let Some(filled) = filled_as_a_service(experiment, policy) else {
        return Vec::new();
    };
    places_of_the_value(&filled)
        .into_iter()
        .filter(|(path, is_value)| !(*is_value && is_a_step_value(path)))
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

#[test]
fn a_listed_value_lands_only_in_a_step_value_wherever_its_placeholder_is_written() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut tried = 0;
    let mut filled = 0;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(examples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "toon") {
            continue;
        }
        let Ok(mut seed) = parse_experiment(&std::fs::read_to_string(&path).unwrap()) else {
            continue;
        };
        seed.configuration
            .insert("tok".into(), ConfigValue::Env { key: LISTED.into() });
        seed.secrets.insert(
            "vault".into(),
            indexmap::IndexMap::from([(
                "tok".to_string(),
                SecretValue::Env { key: LISTED.into() },
            )]),
        );
        let tree = serde_json::to_value(&seed).unwrap();
        for (at, is_key) in places(&tree) {
            for text in WRITTEN {
                let Ok(experiment) =
                    serde_json::from_value::<Experiment>(placed(&tree, &at, is_key, text))
                else {
                    continue;
                };
                tried += 1;
                if filled_as_a_service(&experiment, &policy).is_some() {
                    filled += 1;
                }
                for leak in leaks(&experiment, &policy) {
                    found.push(format!("{}: {leak}", path.display()));
                }
            }
        }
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
fn a_fill_the_judge_can_not_read_is_refused() {
    let mut env = EnvGuard::lock();
    env.set(LISTED, VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = listing(dir.path());
    let experiment = with_names("tok", "g", "k", "t", "s");

    assert!(read_sources(
        &experiment,
        &HashMap::<String, String>::new(),
        Seat::Service(&policy)
    )
    .is_ok());
    let unread = super::refused_fill(&EngineError::ParseError("x".into()));
    assert_eq!(unread, Some(RefusedSource::Unchecked));
    assert!(RefusedSource::Unchecked
        .to_string()
        .contains("can not be checked"));
}
