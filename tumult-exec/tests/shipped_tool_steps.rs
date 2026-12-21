//! The steps of the shipped experiments that run a tool Tumult provides:
//! the judge clears each of them with no policy file on the CLI, the check
//! before a run takes the arguments of each `tumult-http` and `tumult-hold`
//! step and the declared arguments of each script step, and the policy
//! files of the demo stack and the labs stack clear each step under every
//! rule: they list exactly the hosts and targets their steps reach, the
//! sources and load scripts their runs read, and the variables and the
//! program folders their steps need.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use tumult_core::engine::parse_experiment;
use tumult_core::tool_policy::{PolicyFile, Rule, Seat, ToolPolicy, Verdict, HTTP_PLUGIN};
use tumult_core::types::{Experiment, Provider};
use tumult_exec::check::tool_argument_fault;
use tumult_exec::policy::{judge, plugins_of};
use tumult_exec::HOLD_PLUGIN;
use tumult_plugin::arguments::check_arguments;

/// The folders of shipped experiment files, relative to the workspace.
const EXPERIMENT_DIRS: &[&str] = &[
    "examples",
    "demo/experiments",
    "demo/kronika/experiments",
    "gamedays",
    "scripts/proof/rip-phase2",
    "scripts/proof/rip-phase4",
    "scripts/docs-shots/experiments",
    "chaos-lab/agent/experiments",
    "dr-lab/drlab/experiments",
    "perf-lab/perflab/experiments",
    "resilience-lab/reslab/experiments",
];

/// The folders of experiments that the demo stack runs on tumult-mcp, a
/// service: the Tour and the agent run them there, and the Tour step From
/// SLO to DORA runs one of the Krönika folder.
const DEMO_DIRS: &[&str] = &["demo/experiments", "demo/kronika/experiments"];

/// The file that names the examples `scripts/demo-check.sh` runs in
/// tumult-mcp: those of the proof `demo-check`.
const DEMO_EXAMPLES: &str = "examples/expectations.json";

/// The experiments of the labs stack.
const LAB_DIRS: &[&str] = &[
    "chaos-lab/agent/experiments",
    "dr-lab/drlab/experiments",
    "perf-lab/perflab/experiments",
    "resilience-lab/reslab/experiments",
];

/// The native plugin that runs the agentic packs.
const AGENTIC_PLUGIN: &str = "tumult-agentic";

const DEMO_POLICY: &str = "docker/policies/demo.toon";
const LAB_POLICY: &str = "docker/policies/labs.toon";

/// The files that put each policy file in place, with a comment line for
/// each host that names the experiments that call it.
const DEMO_WIRING: &str = "docker/docker-compose.demo.yml";
const LAB_WIRING: &str = "labs/engine/Dockerfile";

/// The values a lab fills in before Tumult reads the file, as the labs
/// stack sets them, and the values the docs screenshots give.
const VALUES: &[(&str, &str)] = &[
    ("shop", "http://shop:5000"),
    ("checkout", "http://shop:5000/checkout"),
    ("orders", "http://dr-orders:8080"),
    ("payment", "http://chaos-target:5000"),
    ("port", "8080"),
    ("hold_s", "30"),
    // The DR lab fills in a ledger and a backup inside the folder for
    // files that it gives the run; here they are named from that folder.
    ("ledger", "run-1/orders.ledger"),
    ("backup", "orders.backup"),
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in the workspace root")
        .to_path_buf()
}

fn read(relative: &str) -> String {
    let path = workspace_root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {relative}: {e}"))
}

fn experiment_files(dirs: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    for dir in dirs {
        let entries = std::fs::read_dir(workspace_root().join(dir))
            .unwrap_or_else(|e| panic!("read {dir}: {e}"));
        for entry in entries {
            let name = entry.expect("a directory entry").file_name();
            let name = name.to_string_lossy();
            let gameday = name.ends_with(".gameday.toon") || name.ends_with(".journal.toon");
            if name.ends_with(".toon") && !gameday {
                files.push(format!("{dir}/{name}"));
            }
        }
    }
    files.sort();
    files
}

/// `text` with each `${name}` of [`VALUES`] filled in and any other plain
/// `${name}` filled with a path, as a lab fills a value before Tumult reads
/// the file. A namespaced `${config.x}` or `${secrets.x.y}` is left to
/// Tumult.
fn filled(text: &str) -> String {
    let values: HashMap<&str, &str> = VALUES.iter().copied().collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let name = &after[..end];
        let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        match values.get(name) {
            Some(value) => out.push_str(value),
            None if plain => {
                out.push_str("/lab/");
                out.push_str(name);
            }
            None => out.push_str(&rest[at..at + 3 + end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn load(file: &str) -> Experiment {
    parse_experiment(&filled(&read(file))).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Every step of `experiment` with its name: the hypothesis, the guards,
/// the controls, the method and the rollbacks.
fn steps(experiment: &Experiment) -> Vec<(String, Provider)> {
    let hypothesis = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|hypothesis| hypothesis.probes.iter());
    let activities = hypothesis
        .chain(experiment.guards.iter().map(|guard| &guard.probe))
        .chain(experiment.method.iter())
        .chain(experiment.rollbacks.iter())
        .map(|step| (step.name.clone(), step.provider.clone()));
    let controls = experiment
        .controls
        .iter()
        .map(|control| (control.name.clone(), control.provider.clone()));
    activities.chain(controls).collect()
}

/// Why the judge, the plugins or the check of the arguments of a tool
/// refuse `provider` with no policy file on the CLI, or `None` when it may
/// run. A process step is not judged here:
/// the count of `scripts/check-process-steps.py` holds those.
fn refusal(provider: &Provider) -> Option<String> {
    let policy = ToolPolicy::without_file().on_seat(Seat::Cli);
    let plugins = plugins_of(&policy);
    match provider {
        Provider::Process { .. } => return None,
        Provider::Script {
            plugin,
            function,
            arguments,
            ..
        } => {
            let Some(found) = plugins.find(plugin) else {
                return Some(format!("{plugin} is not a bundled plugin"));
            };
            let Some(declared) = found.manifest.function(function) else {
                return Some(format!("{plugin} has no function {function}"));
            };
            if let Err(refused) =
                check_arguments(plugin, function, declared.arguments, &as_text(arguments))
            {
                return Some(refused.to_string());
            }
        }
        Provider::Native {
            plugin,
            function,
            arguments,
        } => {
            let known = match plugin.as_str() {
                HTTP_PLUGIN => ["check", "send", "wait_until"].contains(&function.as_str()),
                HOLD_PLUGIN => ["hold", "noop"].contains(&function.as_str()),
                AGENTIC_PLUGIN => ["smoke", "trajectory"].contains(&function.as_str()),
                _ => true,
            };
            if !known {
                return Some(format!("{plugin} has no function {function}"));
            }
            if let Some(fault) = tool_argument_fault(plugin, function, arguments) {
                return Some(fault);
            }
        }
    }
    match judge(&policy, &plugins, &without_placeholders(provider)) {
        Verdict::Cleared { admin: None } => None,
        other => Some(format!("{other:?}")),
    }
}

/// `provider` without an argument whose value still holds a `${...}`: a
/// run judges the step after the fill, and the check of its arguments
/// leaves such a value to the run as well.
fn without_placeholders(provider: &Provider) -> Provider {
    let kept = |arguments: &HashMap<String, serde_json::Value>| {
        arguments
            .iter()
            .filter(|(_, value)| !value.as_str().is_some_and(|text| text.contains("${")))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    };
    match provider {
        Provider::Script {
            plugin,
            function,
            arguments,
            timeout_s,
        } => Provider::Script {
            plugin: plugin.clone(),
            function: function.clone(),
            arguments: kept(arguments),
            timeout_s: *timeout_s,
        },
        Provider::Native {
            plugin,
            function,
            arguments,
        } => Provider::Native {
            plugin: plugin.clone(),
            function: function.clone(),
            arguments: kept(arguments),
        },
        process @ Provider::Process { .. } => process.clone(),
    }
}

/// The arguments of a script step as the step gets them: a text as it
/// is, and any other value as its JSON.
fn as_text(arguments: &HashMap<String, serde_json::Value>) -> HashMap<String, String> {
    arguments
        .iter()
        .map(|(name, value)| {
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (name.clone(), text)
        })
        .collect()
}

/// A step of the kinds the process steps moved to: `tumult-http`,
/// `tumult-hold` and a script plugin. Another native tool, such as
/// `tumult-ssh`, needs an entry of its own and is judged elsewhere.
fn is_moved_kind(provider: &Provider) -> bool {
    match provider {
        Provider::Native { plugin, .. } => {
            plugin == HTTP_PLUGIN || plugin == HOLD_PLUGIN || plugin == AGENTIC_PLUGIN
        }
        Provider::Script { .. } => true,
        Provider::Process { .. } => false,
    }
}

#[test]
fn the_judge_clears_every_tool_step_of_a_shipped_experiment_with_no_policy_file_on_the_cli() {
    let mut refused = Vec::new();
    let mut judged = 0;
    for file in experiment_files(EXPERIMENT_DIRS) {
        for (name, provider) in steps(&load(&file)) {
            if !is_moved_kind(&provider) {
                continue;
            }
            judged += 1;
            if let Some(why) = refusal(&provider) {
                refused.push(format!("{file} {name}: {why}"));
            }
        }
    }
    assert!(judged > 100, "only {judged} steps were judged");
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

#[test]
fn the_judge_clears_every_tool_step_of_a_template_filled_with_its_defaults() {
    let mut refused = Vec::new();
    for template in tumult_authoring::all_templates() {
        let experiment = template
            .instantiate(&HashMap::<String, String>::new())
            .unwrap_or_else(|e| panic!("{}: {e}", template.name));
        for (name, provider) in steps(&experiment) {
            if !is_moved_kind(&provider) {
                continue;
            }
            if let Some(why) = refusal(&provider) {
                refused.push(format!("{} {name}: {why}", template.name));
            }
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            markdown_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            out.push(path);
        }
    }
}

/// The `toon` blocks of a page that parse as an experiment.
fn doc_experiments(page: &str) -> Vec<Experiment> {
    let mut found = Vec::new();
    let mut block: Option<String> = None;
    for line in page.lines() {
        match (&mut block, line.trim_start()) {
            (None, "```toon") => block = Some(String::new()),
            (Some(text), "```") => {
                if let Ok(experiment) = parse_experiment(&filled(text)) {
                    found.push(experiment);
                }
                block = None;
            }
            (Some(text), _) => {
                text.push_str(line);
                text.push('\n');
            }
            (None, _) => {}
        }
    }
    found
}

/// The docs show a plugin of the reader's own in places; only the steps
/// of Tumult's own tools and bundled plugins are judged.
fn is_own_tool(provider: &Provider) -> bool {
    let policy = ToolPolicy::without_file().on_seat(Seat::Cli);
    match provider {
        Provider::Native { plugin, .. } => {
            plugin == HTTP_PLUGIN || plugin == HOLD_PLUGIN || plugin == AGENTIC_PLUGIN
        }
        Provider::Script { plugin, .. } => plugins_of(&policy).find(plugin).is_some(),
        Provider::Process { .. } => false,
    }
}

#[test]
fn the_judge_clears_every_step_of_tumults_own_tools_in_the_docs() {
    let mut pages = Vec::new();
    markdown_files(&workspace_root().join("docs"), &mut pages);
    pages.sort();
    let mut refused = Vec::new();
    let mut judged = 0;
    for page in pages {
        let text = std::fs::read_to_string(&page).expect("a page");
        for experiment in doc_experiments(&text) {
            for (name, provider) in steps(&experiment) {
                if !is_own_tool(&provider) {
                    continue;
                }
                judged += 1;
                if let Some(why) = refusal(&provider) {
                    refused.push(format!("{} {name}: {why}", page.display()));
                }
            }
        }
    }
    assert!(judged > 10, "only {judged} steps were judged");
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// The experiments the demo stack runs in tumult-mcp: those of
/// [`DEMO_DIRS`] and the examples of the proof `demo-check`.
fn demo_files() -> Vec<String> {
    let listing: serde_json::Value =
        serde_json::from_str(&read(DEMO_EXAMPLES)).expect("the expectations of the examples");
    let examples = listing["experiments"]
        .as_object()
        .expect("an object of experiments")
        .iter()
        .filter(|(_, entry)| entry["proof"] == "demo-check")
        .map(|(name, _)| format!("examples/{name}"));
    let mut files = experiment_files(DEMO_DIRS);
    let before = files.len();
    files.extend(examples);
    assert!(files.len() > before, "demo-check runs no example");
    files
}

/// The `host:port` that each `tumult-http` step of `files` calls, with the
/// experiments that call it.
fn called_hosts(files: Vec<String>) -> BTreeMap<String, BTreeSet<String>> {
    let mut hosts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in files {
        let stem = Path::new(&file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("a file name")
            .to_string();
        for (_, provider) in steps(&load(&file)) {
            let Provider::Native {
                plugin, arguments, ..
            } = provider
            else {
                continue;
            };
            if plugin != HTTP_PLUGIN {
                continue;
            }
            let url = arguments["url"].as_str().expect("a url");
            let url = url::Url::parse(url).unwrap_or_else(|e| panic!("{file}: {url}: {e}"));
            let host = format!(
                "{}:{}",
                url.host_str().expect("a host"),
                url.port_or_known_default().expect("a port")
            );
            hosts.entry(host).or_default().insert(stem.clone());
        }
    }
    hosts
}

fn listed_hosts(policy: &str) -> BTreeSet<String> {
    let file =
        PolicyFile::from_bytes(read(policy).as_bytes()).unwrap_or_else(|e| panic!("{policy}: {e}"));
    file.http_hosts.into_iter().collect()
}

/// The comments of `wiring` that say which experiments need a host: each
/// run of comment lines, from a line that names a host to the next one.
fn reasons(wiring: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut open = false;
    for line in read(wiring).lines().map(str::trim) {
        let Some(comment) = line.strip_prefix('#') else {
            open = false;
            continue;
        };
        let names_a_host =
            comment.trim_start().split(' ').next().is_some_and(|word| {
                word.ends_with(':') && word.trim_end_matches(':').contains(':')
            });
        match found.last_mut() {
            Some(last) if open && !names_a_host => last.push_str(comment),
            _ => found.push(comment.to_string()),
        }
        open = true;
    }
    found
}

fn assert_policy_matches(files: Vec<String>, policy: &str, wiring: &str) {
    let called = called_hosts(files);
    let listed = listed_hosts(policy);
    let calls: BTreeSet<String> = called.keys().cloned().collect();
    assert_eq!(
        listed, calls,
        "{policy} must list exactly the hosts the tumult-http steps call: {called:?}"
    );
    let reasons = reasons(wiring);
    for (host, experiments) in &called {
        let named = reasons.iter().any(|line| {
            line.trim_start().starts_with(&format!("{host}:"))
                && experiments.iter().all(|name| line.contains(name.as_str()))
        });
        assert!(
            named,
            "{wiring} needs a comment `# {host}: {}`",
            experiments.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let policy_named = read(wiring).contains(policy.trim_start_matches("docker/"));
    assert!(policy_named, "{wiring} does not put {policy} in place");
}

#[test]
fn the_demo_policy_lists_exactly_the_hosts_the_demo_experiments_call() {
    assert_policy_matches(demo_files(), DEMO_POLICY, DEMO_WIRING);
}

#[test]
fn the_labs_policy_lists_exactly_the_hosts_the_lab_experiments_call() {
    assert_policy_matches(experiment_files(LAB_DIRS), LAB_POLICY, LAB_WIRING);
}

#[test]
fn a_lab_value_is_filled_and_a_namespaced_placeholder_is_left() {
    assert_eq!(
        filled("url: ${shop}/health ${config.x} ${helper} ${"),
        "url: http://shop:5000/health ${config.x} /lab/helper ${"
    );
}

/// The policy of the file `text`, on a service.
fn on_a_service(text: &str) -> ToolPolicy {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("tools.toon");
    std::fs::write(&path, text).expect("the policy file");
    ToolPolicy::load_first(&[path])
        .expect("the policy")
        .on_seat(Seat::Service)
}

/// Each tool step of `files` that `policy` refuses on a service, with
/// the file, the step and the rule.
fn refused_on_a_service(files: &[String], policy: &ToolPolicy) -> Vec<String> {
    let plugins = plugins_of(policy);
    let mut refused = Vec::new();
    for file in files {
        for (name, provider) in steps(&load(file)) {
            if !is_moved_kind(&provider) {
                continue;
            }
            if let Verdict::Refused { rule } = judge(policy, &plugins, &provider) {
                refused.push(format!("{file} {name}: {rule}"));
            }
        }
    }
    refused
}

/// Every tool step of `files` runs on a service under `policy`, and each
/// entry of its `targets` is needed: without it a step is refused.
fn assert_targets_match(files: &[String], policy: &str) {
    let text = read(policy);
    let refused = refused_on_a_service(files, &on_a_service(&text));
    assert!(refused.is_empty(), "{policy}:\n{}", refused.join("\n"));
    let file = PolicyFile::from_bytes(text.as_bytes()).expect("the policy file");
    for entry in &file.targets {
        let without = PolicyFile {
            targets: file
                .targets
                .iter()
                .filter(|t| *t != entry)
                .cloned()
                .collect(),
            ..file.clone()
        };
        let policy_without = on_a_service(&without.to_toon().expect("the policy as TOON"));
        assert!(
            !refused_on_a_service(files, &policy_without).is_empty(),
            "{policy} lists the target {entry}, which no step needs"
        );
    }
}

#[test]
fn the_demo_policy_clears_every_tool_step_of_the_demo_on_a_service_and_lists_no_more() {
    assert_targets_match(&demo_files(), DEMO_POLICY);
}

#[test]
fn the_labs_policy_clears_every_tool_step_of_the_labs_on_a_service_and_lists_no_more() {
    assert_targets_match(&experiment_files(LAB_DIRS), LAB_POLICY);
}

/// The folder that the demo stack mounts the repository folders under, and
/// the workspace of its MCP server: a relative path of an experiment that
/// the server runs is read from here.
const DEMO_MOUNT: &str = "/demo";

/// The k6 scripts that `experiment` starts: the script of its `load` block
/// and the `k6_script` of each `k6-start` step.
fn k6_scripts(experiment: &Experiment) -> Vec<PathBuf> {
    let load = experiment
        .load
        .iter()
        .filter(|load| matches!(load.tool, tumult_core::types::LoadTool::K6))
        .map(|load| load.script.clone());
    let started = steps(experiment)
        .into_iter()
        .filter_map(|(_, provider)| match provider {
            Provider::Script {
                function,
                arguments,
                ..
            } if function == "k6-start" => arguments
                .get("k6_script")
                .and_then(|value| value.as_str())
                .map(PathBuf::from),
            _ => None,
        });
    load.chain(started).collect()
}

/// Why `policy`, on a service, keeps a source of `experiment` from its
/// run: a variable of the host that is not listed, or a secret file out of
/// the listed folders. Empty when every source may be read.
fn refused_sources(experiment: &Experiment, file: &PolicyFile) -> Vec<String> {
    use tumult_core::types::{ConfigValue, SecretValue};
    let policy = on_a_service(&file.to_toon().expect("the policy as TOON"));
    let config = experiment
        .configuration
        .values()
        .filter_map(|value| match value {
            ConfigValue::Env { key } => Some(key.clone()),
            ConfigValue::Inline { .. } => None,
        });
    let secrets = experiment.secrets.values().flat_map(|group| group.values());
    let secret_variables = secrets.clone().filter_map(|value| match value {
        SecretValue::Env { key } => Some(key.clone()),
        SecretValue::File { .. } => None,
    });
    let mut refused: Vec<String> = config
        .chain(secret_variables)
        .filter_map(|name| {
            policy
                .reads_variable(&name)
                .err()
                .map(|rule| format!("the variable {name}: {rule}"))
        })
        .collect();
    for value in secrets {
        let SecretValue::File { path } = value else {
            continue;
        };
        let listed = file
            .secret_sources
            .iter()
            .any(|folder| path.starts_with(folder));
        if !listed {
            refused.push(format!("the secret file {}", path.display()));
        }
    }
    refused
}

#[test]
fn every_step_of_each_stack_reads_only_the_sources_its_policy_lists() {
    for (files, policy) in [
        (demo_files(), DEMO_POLICY),
        (experiment_files(LAB_DIRS), LAB_POLICY),
    ] {
        let file = PolicyFile::from_bytes(read(policy).as_bytes()).expect("the policy file");
        let refused: Vec<String> = files
            .iter()
            .flat_map(|name| {
                refused_sources(&load(name), &file)
                    .into_iter()
                    .map(move |why| format!("{name}: {why}"))
            })
            .collect();
        assert!(refused.is_empty(), "{policy}:\n{}", refused.join("\n"));
    }
}

#[test]
fn the_demo_policy_lists_the_folder_of_each_k6_script_the_demo_server_may_start_and_no_more() {
    let file = PolicyFile::from_bytes(read(DEMO_POLICY).as_bytes()).expect("the demo policy");
    let mut files = demo_files();
    files.extend(experiment_files(&["examples"]));
    let scripts: BTreeSet<PathBuf> = files
        .iter()
        .flat_map(|file| k6_scripts(&load(file)))
        .map(|script| Path::new(DEMO_MOUNT).join(script))
        .collect();
    assert!(
        !scripts.is_empty(),
        "no shipped experiment starts a k6 script"
    );
    let unlisted: Vec<_> = scripts
        .iter()
        .filter(|script| {
            !file
                .load_scripts
                .iter()
                .any(|folder| script.starts_with(folder))
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "{DEMO_POLICY} lists no folder of {unlisted:?}"
    );
    for folder in &file.load_scripts {
        assert!(
            scripts.iter().any(|script| script.starts_with(folder)),
            "{DEMO_POLICY} lists the load script folder {}, which no script needs",
            folder.display()
        );
        let mounted = folder
            .strip_prefix(DEMO_MOUNT)
            .expect("a folder of the demo mount");
        assert!(
            read(DEMO_WIRING).contains(&format!(
                "../{}:{DEMO_MOUNT}/{}:ro",
                mounted.iter().next().unwrap().to_string_lossy(),
                mounted.iter().next().unwrap().to_string_lossy()
            )),
            "{DEMO_WIRING} mounts no read-only folder for {}",
            folder.display()
        );
    }
}

/// The helpers of the lab steps, and the variables of the environment of
/// the run that a program of a lab step reads itself.
const LAB_HELPERS: &[&str] = &[
    "chaos-lab/agent/lab_activity.py",
    "dr-lab/drlab/dr_activity.py",
    "perf-lab/perflab/shop_activity.py",
    "resilience-lab/reslab/resilience_activity.py",
];
const LAB_PROGRAM_VARIABLES: &[(&str, &str)] = &[("psql", "PGPASSWORD")];

#[test]
fn the_labs_policy_passes_each_variable_a_lab_step_reads_and_no_more() {
    let file = PolicyFile::from_bytes(read(LAB_POLICY).as_bytes()).expect("the labs policy");
    let quoted = regex_lite::Regex::new(r#""(LAB_[A-Z_]+)""#).expect("the pattern");
    let mut read_by_steps: BTreeSet<String> = LAB_HELPERS
        .iter()
        .flat_map(|helper| {
            let text = read(helper);
            quoted
                .captures_iter(&text)
                .map(|found| found[1].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let programs: BTreeSet<String> = experiment_files(LAB_DIRS)
        .iter()
        .flat_map(|file| steps(&load(file)))
        .filter_map(|(_, provider)| match provider {
            Provider::Process { path, .. } => Some(path),
            _ => None,
        })
        .collect();
    for (program, name) in LAB_PROGRAM_VARIABLES {
        if programs.contains(*program) {
            read_by_steps.insert((*name).to_string());
        }
    }
    let passed: BTreeSet<String> = file.step_env.iter().cloned().collect();
    assert_eq!(passed, read_by_steps, "{LAB_POLICY} step_env");
    for name in &passed {
        assert!(
            tumult_core::spawn::environment::may_pass(name),
            "a step never gets {name}"
        );
    }
}

#[test]
fn the_labs_policy_finds_the_programs_of_a_lab_step_on_the_path_of_the_image() {
    let file = PolicyFile::from_bytes(read(LAB_POLICY).as_bytes()).expect("the labs policy");
    let wiring = read(LAB_WIRING);
    let image_path = wiring
        .lines()
        .find_map(|line| line.trim().strip_prefix("PATH="))
        .expect("the image sets PATH")
        .trim_end_matches(" \\")
        .trim();
    let first: Vec<&str> = image_path
        .split(':')
        .take_while(|folder| *folder != "$PATH")
        .collect();
    assert!(!first.is_empty(), "the image puts no folder first on PATH");
    assert_eq!(
        file.step_path.iter().take(first.len()).collect::<Vec<_>>(),
        first,
        "{LAB_POLICY} step_path starts with the folders the image puts first"
    );
    let system = tumult_core::spawn::environment::STEP_PATH;
    assert_eq!(
        file.step_path[first.len()..],
        *system,
        "{LAB_POLICY} step_path keeps the system folders after them"
    );
}

/// Why the judge refuses the native step `provider` for its names, or for
/// a rule it judges first that would hide them: a name its function does
/// not declare, a name twice, a name in another case, a placeholder in the
/// function or a variable no step may set. `None` for any other verdict,
/// such as an entry the operator must add.
fn names_refused(provider: &Provider, seat: Seat) -> Option<String> {
    let policy = ToolPolicy::without_file().on_seat(seat);
    let plugins = plugins_of(&policy);
    match judge(&policy, &plugins, provider) {
        Verdict::Refused {
            rule:
                rule @ (Rule::ArgumentNotDeclared { .. }
                | Rule::ArgumentNameTwice { .. }
                | Rule::ArgumentNameCase { .. }
                | Rule::NativeNameFilled
                | Rule::ControlVariableSet
                | Rule::StepVariableRefused),
        } => Some(rule.to_string()),
        _ => None,
    }
}

/// Each step of a native tool Tumult builds in, such as `tumult-ssh` or
/// `tumult-kubernetes`, of the shipped experiments, of each template filled
/// with its defaults and of the docs, with where it is.
fn native_steps() -> Vec<(String, Provider)> {
    let registry = tumult_exec::native_registry();
    let is_native = |provider: &Provider| matches!(provider, Provider::Native { plugin, .. } if registry.get(plugin).is_some());
    let mut found = Vec::new();
    for file in experiment_files(EXPERIMENT_DIRS) {
        for (name, provider) in steps(&load(&file)) {
            found.push((format!("{file} {name}"), provider));
        }
    }
    for template in tumult_authoring::all_templates() {
        let experiment = template
            .instantiate(&HashMap::<String, String>::new())
            .unwrap_or_else(|e| panic!("{}: {e}", template.name));
        for (name, provider) in steps(&experiment) {
            found.push((format!("template {} {name}", template.name), provider));
        }
    }
    let mut pages = Vec::new();
    markdown_files(&workspace_root().join("docs"), &mut pages);
    pages.sort();
    for page in pages {
        let text = std::fs::read_to_string(&page).expect("a page");
        for experiment in doc_experiments(&text) {
            for (name, provider) in steps(&experiment) {
                found.push((format!("{} {name}", page.display()), provider));
            }
        }
    }
    found.retain(|(_, provider)| is_native(provider));
    found
}

#[test]
fn every_shipped_native_step_names_only_what_its_function_declares_on_both_seats() {
    let steps = native_steps();
    let mut refused = Vec::new();
    let mut plugins = BTreeSet::new();
    for (place, provider) in &steps {
        if let Provider::Native { plugin, .. } = provider {
            plugins.insert(plugin.clone());
        }
        for seat in [Seat::Cli, Seat::Service] {
            if let Some(why) = names_refused(provider, seat) {
                refused.push(format!("{place} ({seat:?}): {why}"));
            }
        }
    }
    assert!(steps.len() > 150, "only {} native steps", steps.len());
    for plugin in [
        "tumult-cloud",
        "tumult-ssh",
        "tumult-kubernetes",
        "tumult-net",
        "tumult-windows",
    ] {
        assert!(plugins.contains(plugin), "no shipped step of {plugin}");
    }
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

#[test]
fn the_walk_of_native_steps_finds_a_name_a_function_does_not_declare() {
    let step = Provider::Native {
        plugin: "tumult-kubernetes".into(),
        function: "drain_node".into(),
        arguments: HashMap::from([
            ("name".to_string(), serde_json::json!("node-1")),
            ("label_selector".to_string(), serde_json::json!("app=x")),
        ]),
    };
    for seat in [Seat::Cli, Seat::Service] {
        let why = names_refused(&step, seat).expect("refused for its names");
        assert!(why.contains("label_selector"), "{why}");
    }
}
