//! Every shipped experiment, lab, template and docs example follows the
//! rules of names and of where a value of the server goes: each name of
//! its configuration and secrets is plain, and a value of the server fills
//! only the value of an argument or of an env entry of a step's own
//! provider. A daemon or an MCP server that lists what such a file reads
//! runs it.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tumult_core::engine::{parse_experiment, read_sources, RefusedSource, SourcesError};
use tumult_core::tool_policy::{PolicyFile, ToolPolicy};
use tumult_core::types::{ConfigValue, Experiment, SecretValue};

/// The folders the walk for experiment files skips: built or fetched
/// files, never shipped as experiments.
const SKIPPED: &[&str] = &[".git", "target", "node_modules", "web/build"];

/// The folders of the docs whose `toon` examples are judged.
const DOC_DIRS: &[&str] = &["docs"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in the workspace root")
        .to_path_buf()
}

/// Whether the TOON `text` reads as a whole experiment: a title and a
/// method at its top level.
fn is_an_experiment(text: &str) -> bool {
    text.lines().any(|line| line.starts_with("title:"))
        && text.lines().any(|line| line.starts_with("method"))
}

/// Each `.toon` experiment file below `dir`, but game days, journals and
/// the folders of [`SKIPPED`].
fn experiment_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        let relative = path.strip_prefix(workspace_root()).unwrap_or(&path);
        if SKIPPED
            .iter()
            .any(|skip| relative == Path::new(skip) || path.file_name() == Some(skip.as_ref()))
        {
            continue;
        }
        if path.is_dir() {
            experiment_files(&path, found);
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let other = name.ends_with(".gameday.toon") || name.ends_with(".journal.toon");
        if path.extension().is_some_and(|ext| ext == "toon") && !other {
            let text = std::fs::read_to_string(&path).unwrap();
            if is_an_experiment(&text) {
                found.push(path);
            }
        }
    }
}

/// Each markdown file below `dir`.
fn markdown_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            markdown_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
}

/// The `toon` blocks of the markdown `text` that read as a whole
/// experiment: they hold a title and a method, and leave no part out.
fn toon_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim() != "```toon" {
            continue;
        }
        let block: Vec<&str> = lines.by_ref().take_while(|l| l.trim() != "```").collect();
        let block = block.join("\n") + "\n";
        let elided = block.lines().any(|line| line.trim() == "...");
        if block.starts_with("title:") && block.contains("\nmethod") && !elided {
            blocks.push(block);
        }
    }
    blocks
}

/// `text` and a value for each plain `${name}`, as a caller or a lab gives
/// it. A namespaced `${config.x}` or `${secrets.x.y}` is left to Tumult, and
/// a shell expansion such as `${NAME:-25}` to the shell.
fn with_caller_values(text: &str) -> (String, HashMap<String, String>) {
    let mut vars = HashMap::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            break;
        };
        let name = &after[..end];
        if !name.contains('.') && tumult_core::engine::is_a_var_name(name) {
            vars.insert(name.to_string(), format!("value-of-{name}"));
        }
        rest = &after[end..];
    }
    (text.to_string(), vars)
}

/// The variables of the host `experiment` reads.
fn variables(experiment: &Experiment) -> Vec<String> {
    let config = experiment
        .configuration
        .values()
        .filter_map(|value| match value {
            ConfigValue::Env { key } => Some(key.clone()),
            ConfigValue::Inline { .. } => None,
        });
    let secrets = experiment
        .secrets
        .values()
        .flat_map(|group| group.values())
        .filter_map(|value| match value {
            SecretValue::Env { key } => Some(key.clone()),
            SecretValue::File { .. } => None,
        });
    config.chain(secrets).collect()
}

/// The policy of a service whose file, in `folder`, lists `names` under
/// `env_names`.
fn listing(folder: &Path, names: &[&str]) -> ToolPolicy {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(folder).unwrap();
    let file = PolicyFile {
        env_names: names.iter().map(ToString::to_string).collect(),
        ..PolicyFile::default()
    };
    let path = folder.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    ToolPolicy::load_first(&[path]).unwrap()
}

/// Why the text `text` breaks the rule of names or of the fields of a
/// value of the server, or `None` when it keeps both. `scratch` holds the
/// policy file of a service that lists each variable the text reads.
fn broken(text: &str, scratch: &Path) -> Option<String> {
    let (text, vars) = with_caller_values(text);
    let experiment = match parse_experiment(&text) {
        Ok(experiment) => experiment,
        Err(error) => return Some(error.to_string()),
    };
    let names = variables(&experiment);
    let names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !tumult_core::spawn::environment::a_run_never_reads(name))
        .collect();
    let policy = listing(scratch, &names);
    let Err(SourcesError::Refused(refusal)) = read_sources(&experiment, &vars, &policy) else {
        return None;
    };
    let fields: Vec<String> = refusal
        .refused
        .iter()
        .filter(|refused| {
            matches!(
                refused,
                RefusedSource::Field { .. } | RefusedSource::Unchecked
            )
        })
        .map(ToString::to_string)
        .collect();
    (!fields.is_empty()).then(|| fields.join("; "))
}

#[test]
fn every_shipped_experiment_and_template_keeps_the_rules_of_names_and_fields() {
    let scratch = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    experiment_files(&workspace_root(), &mut files);
    files.sort();
    assert!(files.len() > 50, "found only {} files", files.len());

    let broken: Vec<String> = files
        .iter()
        .enumerate()
        .filter_map(|(at, file)| {
            let text = std::fs::read_to_string(file).unwrap();
            broken(&text, &scratch.path().join(at.to_string()))
                .map(|why| format!("{}: {why}", file.display()))
        })
        .collect();

    assert!(broken.is_empty(), "{broken:#?}");
}

#[test]
fn every_docs_example_keeps_the_rules_of_names_and_fields() {
    let scratch = tempfile::tempdir().unwrap();
    let mut pages = vec![workspace_root().join("README.md")];
    for dir in DOC_DIRS {
        markdown_files(&workspace_root().join(dir), &mut pages);
    }
    let mut judged = 0;
    let mut broken_blocks = Vec::new();
    for page in &pages {
        let text = std::fs::read_to_string(page).unwrap();
        for (at, block) in toon_blocks(&text).iter().enumerate() {
            judged += 1;
            let scratch = scratch.path().join(judged.to_string());
            if let Some(why) = broken(block, &scratch) {
                broken_blocks.push(format!("{} block {at}: {why}", page.display()));
            }
        }
    }

    assert!(judged > 0, "no toon example in the docs");
    assert!(broken_blocks.is_empty(), "{broken_blocks:#?}");
}
