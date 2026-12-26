//! The refusal texts of the tool policy name only what is there today: a
//! `tumult tools` command the CLI has, and a `TUMULT_` variable that the
//! code of Tumult or of a bundled plugin reads.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use tumult_core::tool_policy::{
    HttpRule, Rule, ServiceEntry, ALLOW_LOAD_FOLDER, HOW_TO_ALLOW, HOW_TO_ALLOW_ENV,
    HOW_TO_ALLOW_SECRET_FOLDER, LOAD_SCRIPT_RULE, WRITE_RULE,
};

/// Every HTTP rule. The match has no catch-all, so a new rule must be
/// added here.
fn every_http_rule() -> Vec<HttpRule> {
    let all = vec![
        HttpRule::UrlNotValid,
        HttpRule::MetadataAddress,
        HttpRule::LocalAddress,
        HttpRule::HostNotListed,
        HttpRule::ServiceHostNotListed,
        HttpRule::HeaderNotAllowed,
        HttpRule::HeaderNameNotValid,
        HttpRule::BodyRegexNotValid,
        HttpRule::RedirectCarries,
    ];
    for rule in &all {
        match rule {
            HttpRule::UrlNotValid
            | HttpRule::MetadataAddress
            | HttpRule::LocalAddress
            | HttpRule::HostNotListed
            | HttpRule::ServiceHostNotListed
            | HttpRule::HeaderNotAllowed
            | HttpRule::HeaderNameNotValid
            | HttpRule::BodyRegexNotValid
            | HttpRule::RedirectCarries => {}
        }
    }
    all
}

/// Every rule of the judge, each form of a rule with fields once. The
/// match has no catch-all, so a new rule must be added here.
fn every_rule() -> Vec<Rule> {
    let argument = || "target".to_string();
    let function = || "tumult-network/add-latency".to_string();
    let mut all = vec![
        Rule::ProcessNotListed,
        Rule::EntryExpired {
            on: "2026-01-01".into(),
        },
        Rule::PluginNotProvided,
        Rule::RemoteNotListed,
        Rule::RemoteHostNotListed,
        Rule::ImageNotListed,
        Rule::LoadToolNotProvided,
        Rule::ControlVariableSet,
        Rule::StepVariableRefused,
        Rule::ServiceStepVariableRefused,
        Rule::NativeNameFilled,
        Rule::TargetNotListed {
            argument: argument(),
        },
        Rule::TargetMetadata {
            argument: argument(),
        },
        Rule::TargetNotAHost {
            argument: argument(),
        },
        Rule::TargetNotAPort {
            argument: argument(),
        },
        Rule::TargetEveryAddress {
            argument: argument(),
            function: function(),
        },
        Rule::CloudNotListed {
            function: "aws/ec2_stop_instance".into(),
        },
        Rule::CloudDestroys {
            function: "aws/ec2_terminate_instance".into(),
        },
        Rule::ClusterWide,
        Rule::NoopServerValue,
        Rule::NetworkPolicyNamespace,
        Rule::DockerSocketNeeded {
            function: function(),
            over: "tcp".into(),
        },
        Rule::DockerContextUnknown {
            function: function(),
        },
        Rule::ArgumentNameTwice {
            argument: argument(),
        },
        Rule::ArgumentNameCase {
            argument: argument(),
        },
        Rule::ArgumentForm {
            argument: argument(),
            function: function(),
        },
        Rule::ArgumentNotDeclared {
            argument: argument(),
            function: function(),
        },
    ];
    for entry in [
        ServiceEntry::Plain,
        ServiceEntry::EveryAddress {
            argument: argument(),
        },
        ServiceEntry::Value {
            argument: "pg_database".into(),
        },
    ] {
        all.push(Rule::FunctionNotListed {
            function: function(),
            entry,
        });
    }
    all.extend(every_http_rule().into_iter().map(Rule::Http));
    for rule in &all {
        match rule {
            Rule::ProcessNotListed
            | Rule::EntryExpired { .. }
            | Rule::PluginNotProvided
            | Rule::RemoteNotListed
            | Rule::RemoteHostNotListed
            | Rule::ImageNotListed
            | Rule::LoadToolNotProvided
            | Rule::ControlVariableSet
            | Rule::StepVariableRefused
            | Rule::ServiceStepVariableRefused
            | Rule::Http(_)
            | Rule::NativeNameFilled
            | Rule::FunctionNotListed { .. }
            | Rule::TargetNotListed { .. }
            | Rule::TargetMetadata { .. }
            | Rule::TargetNotAHost { .. }
            | Rule::TargetNotAPort { .. }
            | Rule::TargetEveryAddress { .. }
            | Rule::CloudNotListed { .. }
            | Rule::CloudDestroys { .. }
            | Rule::ClusterWide
            | Rule::NoopServerValue
            | Rule::NetworkPolicyNamespace
            | Rule::DockerSocketNeeded { .. }
            | Rule::DockerContextUnknown { .. }
            | Rule::ArgumentNameTwice { .. }
            | Rule::ArgumentNameCase { .. }
            | Rule::ArgumentForm { .. }
            | Rule::ArgumentNotDeclared { .. } => {}
        }
    }
    all
}

/// Every refusal text of the tool policy: each rule of the judge and the
/// fixed lines that say how an admin allows a step.
fn refusal_texts() -> Vec<String> {
    let fixed = [
        HOW_TO_ALLOW,
        HOW_TO_ALLOW_ENV,
        HOW_TO_ALLOW_SECRET_FOLDER,
        LOAD_SCRIPT_RULE,
        ALLOW_LOAD_FOLDER,
        WRITE_RULE,
    ];
    every_rule()
        .iter()
        .map(ToString::to_string)
        .chain(fixed.iter().map(ToString::to_string))
        .collect()
}

/// The subcommands of `tumult tools`, as its help lists them.
fn tools_subcommands() -> BTreeSet<String> {
    let home = tempfile::tempdir().expect("a home");
    let output = Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(["tools", "--help"])
        .env_clear()
        .env("HOME", home.path())
        .env("TUMULT_LAKE_PATH", home.path().join("lake.duckdb"))
        .output()
        .expect("run tumult tools --help");
    assert!(output.status.success(), "tumult tools --help failed");
    let help = String::from_utf8(output.stdout).expect("the help is UTF-8");
    help.lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|rest| !rest.starts_with(' '))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// The word after each `tumult tools` in `text`.
fn tools_commands_in(text: &str) -> Vec<String> {
    text.match_indices("tumult tools ")
        .filter_map(|(at, said)| text[at + said.len()..].split_whitespace().next())
        .map(|word| word.trim_end_matches([',', '.', ';', ')']).to_string())
        .collect()
}

#[test]
fn every_tumult_tools_command_a_refusal_names_is_a_subcommand_of_the_cli() {
    let known = tools_subcommands();
    assert!(known.contains("allow-step"), "{known:?}");
    let mut named = 0;

    for text in refusal_texts() {
        for command in tools_commands_in(&text) {
            named += 1;
            assert!(
                known.contains(&command),
                "`tumult tools {command}` is no subcommand of the CLI: {text}"
            );
        }
    }

    assert!(named > 5, "the texts name {named} commands");
}

/// Each exact `TUMULT_` name in `text`; a start of a name, such as
/// `TUMULT_CONFIG_`, is left out.
fn variables_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices("TUMULT_") {
        if text[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let name: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if !name.ends_with('_') {
            found.push(name);
        }
    }
    found
}

/// The root of the repository.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the root of the repository")
        .to_path_buf()
}

/// The files that hold code that may read a variable: the source of each
/// crate and the scripts of the bundled plugins. Tests are left out, and
/// so are the lists of names that only judge a variable.
fn code_files() -> Vec<PathBuf> {
    let lists = [
        root().join("tumult-spawn/src/environment.rs"),
        root().join("tumult-core/src/tool_policy/judge.rs"),
    ];
    let mut files = Vec::new();
    let mut todo = vec![root().join("plugins")];
    for entry in std::fs::read_dir(root()).expect("read the root") {
        let crate_source = entry.expect("an entry").path().join("src");
        if crate_source.is_dir() {
            todo.push(crate_source);
        }
    }
    while let Some(folder) = todo.pop() {
        for entry in std::fs::read_dir(&folder).expect("read a folder") {
            let path = entry.expect("an entry").path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if name == "tests" || name.ends_with("tests.rs") || name == "tests.rs" {
                continue;
            }
            if path.is_dir() {
                todo.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "rs" || extension == "sh")
                && !lists.contains(&path)
            {
                files.push(path);
            }
        }
    }
    files
}

#[test]
fn every_variable_a_refusal_names_is_one_tumult_reads() {
    let code: Vec<String> = code_files()
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect();
    let named: BTreeSet<String> = refusal_texts()
        .iter()
        .flat_map(|text| variables_in(text))
        .collect();
    assert!(named.contains("TUMULT_K6_BINARY"), "{named:?}");

    let unread: Vec<&String> = named
        .iter()
        .filter(|name| !code.iter().any(|file| file.contains(name.as_str())))
        .collect();

    assert!(
        unread.is_empty(),
        "a refusal names a variable that no code of Tumult reads: {unread:?}"
    );
}

/// The words a next step may start with: each asks the reader to do one
/// thing.
const TO_DO: [&str; 10] = [
    "Ask", "Call", "Correct", "Give", "Leave", "Name", "Remove", "Set", "Use", "Write",
];

#[test]
fn every_rule_says_what_happened_why_and_what_to_do_next() {
    for rule in every_rule() {
        let words = rule.words();
        let id = rule.id();
        for (part, text) in [
            ("what", &words.what),
            ("why", &words.why),
            ("next", &words.next),
        ] {
            assert!(text.len() > 10, "{id} has no {part}: {text:?}");
            assert_eq!(text.trim(), text, "{id}, {part}");
        }
        // It reads on after the name of the step, and the why is a sentence.
        assert!(
            words.what.starts_with(|c: char| c.is_ascii_lowercase()) && !words.what.ends_with('.'),
            "{id}: {}",
            words.what
        );
        assert!(
            words.why.starts_with(|c: char| c.is_ascii_uppercase()) && words.why.ends_with('.'),
            "{id}: {}",
            words.why
        );
        assert!(
            TO_DO.iter().any(|verb| words.next.starts_with(verb)),
            "{id} does not start with something to do: {}",
            words.next
        );
        assert_ne!(words.what, words.why, "{id}");
        assert_ne!(words.why, words.next, "{id}");
    }
}

#[test]
fn a_refusal_that_names_a_command_of_an_admin_says_to_ask_one() {
    for rule in every_rule() {
        let next = rule.words().next;
        if let Some((before, _)) = next.split_once("tumult tools ") {
            assert!(before.contains("sk an admin, who can "), "{next}");
        }
    }
}

#[test]
fn a_refusal_starts_with_no_name_of_a_list_of_the_policy_file() {
    for rule in every_rule() {
        let words = rule.words();
        for list in [
            "allow_steps",
            "allow_remote",
            "allow_plugins",
            "service_functions",
            "http_hosts",
            "targets list",
            "tool policy",
        ] {
            let start = format!("{} {}", words.what, words.why);
            assert!(!start.contains(list), "{}: {start}", rule.id());
        }
    }
}
