use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use tumult_test_utils::EnvGuard;

use super::*;
use crate::manifest::{ArgumentType, ScriptArgument};

/// A temporary home with no folder for files named by the operator.
struct Home {
    env: EnvGuard,
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let mut env = EnvGuard::lock();
        let dir = tempfile::tempdir().unwrap();
        env.set("HOME", dir.path()).remove(FILES_DIR);
        Self { env, dir }
    }

    /// The path `name` in the home, with every link followed.
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }
}

/// Each of `names`, declared as text that takes any value.
fn declared(names: &[&str]) -> Vec<ScriptArgument> {
    names
        .iter()
        .map(|name| ScriptArgument {
            name: (*name).to_string(),
            kind: ArgumentType::Text,
            required: false,
            default: None,
            pattern: None,
            min: None,
            max: None,
            values: Vec::new(),
            description: String::new(),
            target: None,
            reached_from: None,
            port_of: None,
            absent: None,
        })
        .collect()
}

fn arguments(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect()
}

/// What a step of `tumult-db-postgres` gets for the backup file `value`.
fn backup_path(value: &str) -> Result<String, ArgumentRefused> {
    let given = arguments(&[("backup_path", value)]);
    arguments_of_a_step(
        "tumult-db-postgres",
        "backup",
        &declared(&["backup_path"]),
        &given,
    )
    .map(|mut got| got.remove("backup_path").unwrap())
}

/// What a step of `tumult-loadtest` gets for the k6 output `value`.
fn k6_out(value: &str) -> Result<String, ArgumentRefused> {
    let given = arguments(&[("k6_out", value)]);
    arguments_of_a_step(
        "tumult-loadtest",
        "k6-start",
        &declared(&["k6_out"]),
        &given,
    )
    .map(|mut got| got.remove("k6_out").unwrap())
}

#[test]
fn an_argument_has_one_rule_and_its_name_is_in_small_letters() {
    let names: BTreeSet<(&str, &str)> = ARGUMENT_RULES
        .iter()
        .map(|rule| (rule.plugin, rule.argument))
        .collect();

    assert_eq!(names.len(), ARGUMENT_RULES.len(), "a rule is there twice");
    for (_, argument) in names {
        assert_eq!(argument, argument.to_lowercase());
    }
}

#[test]
fn the_refusal_of_a_setting_names_the_argument_and_the_variable() {
    let given = arguments(&[("Pumba_Image", "registry/other"), ("duration", "3")]);

    let refused = refuse_operator_settings("tumult-pumba", &given).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "argument `Pumba_Image`: only the operator names what this plugin starts. Remove \
         it from the experiment, and set TUMULT_PUMBA_IMAGE in the environment of Tumult"
    );
}

#[test]
fn a_setting_of_one_plugin_is_a_plain_argument_of_another() {
    let given = arguments(&[("pumba_image", "x"), ("image", "y")]);
    let both = declared(&["pumba_image", "image"]);

    assert_eq!(refuse_operator_settings("other", &given), Ok(()));
    assert_eq!(arguments_of_a_step("other", "f", &both, &given), Ok(given));
}

#[test]
fn an_argument_with_no_rule_and_an_empty_file_stay_as_they_are() {
    let home = Home::new();
    let given = arguments(&[("pg_database", "/orders"), ("backup_path", "")]);

    let both = declared(&["pg_database", "backup_path"]);
    let got = arguments_of_a_step("tumult-db-postgres", "backup", &both, &given);

    assert_eq!(got, Ok(given));
    assert!(!home.path(".tumult").exists(), "no step named a file");
}

#[test]
fn a_file_gets_its_full_path_in_a_folder_that_only_the_user_reads() {
    let home = Home::new();
    let expected = home.path(".tumult/files/db/orders.dump");

    assert_eq!(
        backup_path("db/orders.dump").unwrap(),
        expected.display().to_string()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::fs::metadata(home.path(".tumult/files")).unwrap();
        assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn a_path_inside_the_folder_may_be_written_in_full_or_with_dots() {
    let home = Home::new();
    let folder = home.path(".tumult/files");
    std::fs::create_dir_all(folder.join("db")).unwrap();
    let dump = folder.join("orders.dump").display().to_string();

    for value in [dump.as_str(), "./orders.dump", "db/../orders.dump"] {
        assert_eq!(backup_path(value).as_deref(), Ok(dump.as_str()), "{value}");
    }
}

#[test]
fn the_folder_itself_is_no_file_for_a_step() {
    let home = Home::new();
    std::fs::create_dir_all(home.path(".tumult/files/db")).unwrap();

    for value in [".", "db/.."] {
        let refused = backup_path(value).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "argument `backup_path`: it must name a file inside the folder for files. The \
             operator sets that folder in TUMULT_FILES_DIR (default: ~/.tumult/files)"
        );
    }
}

#[test]
fn an_empty_name_of_the_folder_reads_as_no_name() {
    let mut home = Home::new();
    home.env.set(FILES_DIR, "");

    let path = backup_path("orders.dump").unwrap();

    let expected = home.path(".tumult/files/orders.dump");
    assert_eq!(path, expected.display().to_string());
}

#[test]
fn a_folder_the_operator_names_from_the_current_folder_works() {
    let mut home = Home::new();
    home.env.set(FILES_DIR, "target/a-folder-that-is-not-there");

    let folder = files_folder().unwrap();

    assert!(folder.is_absolute(), "{folder:?}");
    assert!(inside(&folder, "orders.dump").is_some());
}

#[test]
fn a_file_is_refused_when_no_variable_names_a_folder() {
    let mut home = Home::new();
    home.env.remove("HOME");

    let refused = backup_path("orders.dump").unwrap_err();

    assert_eq!(
        refused.to_string(),
        "argument `backup_path`: there is no folder for files: the operator must set \
         TUMULT_FILES_DIR or HOME"
    );
}

#[test]
fn a_folder_that_cannot_be_made_refuses_the_file() {
    let mut home = Home::new();
    std::fs::write(home.path("a-file"), "").unwrap();
    home.env.set(FILES_DIR, home.path("a-file/files"));

    let refused = backup_path("orders.dump").unwrap_err();

    assert_eq!(refused.argument, "backup_path");
    let reason = "the folder for files (TUMULT_FILES_DIR) cannot be made: ";
    assert!(refused.reason.starts_with(reason), "{refused}");
}

#[test]
fn an_output_that_writes_a_file_writes_it_in_the_folder() {
    let home = Home::new();
    let path = home.path(".tumult/files/load.json").display().to_string();

    assert_eq!(k6_out("json=load.json"), Ok(format!("json={path}")));
    assert_eq!(k6_out("csv=load.json"), Ok(format!("csv={path}")));
}

#[test]
fn an_output_that_writes_no_file_stays_as_it_is() {
    let home = Home::new();
    for value in [
        "cloud",
        "json",
        "influxdb",
        "influxdb=http://localhost:8086/k6",
        "opentelemetry",
    ] {
        assert_eq!(k6_out(value).as_deref(), Ok(value));
    }
    assert!(!home.path(".tumult").exists(), "no output named a file");
}

#[test]
fn an_output_that_can_write_another_file_is_refused() {
    let _home = Home::new();
    for value in [
        "csv",
        "csv=fileName=load.csv",
        "csv=a,b",
        "json=a=b",
        "web-dashboard=export=page.html",
        "cloudy",
        "=x",
        "cloud=https://ingest.example.test",
        "opentelemetry=http://collector.example.test",
        "experimental-prometheus-rw=http://metrics.example.test",
        "json=",
    ] {
        let refused = k6_out(value).unwrap_err().to_string();
        assert_eq!(
            refused,
            "argument `k6_out`: it must be json= or csv= and a plain file name, influxdb \
             alone or with = and an address, or one of cloud, experimental-opentelemetry, \
             experimental-prometheus-rw, json, opentelemetry. The operator can name another \
             output in TUMULT_K6_OUT",
            "{value}"
        );
    }
    let refused = k6_out("json=/orders.json").unwrap_err();
    assert!(refused.reason.contains(FILES_DIR), "{refused}");
}

#[test]
fn a_check_refuses_the_files_a_step_would_and_makes_no_folder() {
    let home = Home::new();
    let all = declared(&["ledger_path", "backup_path", "pg_port"]);
    let check = |pairs: &[(&str, &str)]| {
        check_arguments("tumult-db-postgres", "backup", &all, &arguments(pairs))
    };

    assert_eq!(check(&[("ledger_path", "orders.ledger")]), Ok(()));
    assert!(!home.path(".tumult").exists(), "a check only reads");

    let refused = check(&[("ledger_path", "/orders.ledger")]).unwrap_err();
    assert_eq!(refused.argument, "ledger_path");
    let refused = check(&[("backup_path", "../orders.dump"), ("pg_port", "${PORT}")]).unwrap_err();
    assert_eq!(refused.argument, "backup_path");
}

#[test]
fn a_check_leaves_a_value_that_is_not_filled_yet_to_the_step() {
    let _home = Home::new();
    let unfilled = arguments(&[("k6_out", "${OUT}"), ("k6_results", "/tmp/${NAME}.json")]);
    let both = declared(&["k6_out", "k6_results"]);

    assert_eq!(
        check_arguments("tumult-loadtest", "k6-start", &both, &unfilled),
        Ok(())
    );
    let image = arguments(&[("pumba_image", "${IMAGE}")]);
    let refused = check_arguments("tumult-pumba", "netem-delay", &[], &image);
    assert_eq!(refused.unwrap_err().argument, "pumba_image");
}

#[test]
fn an_argument_that_its_function_does_not_declare_is_refused_before_the_run_and_at_the_step() {
    let _home = Home::new();
    let given = arguments(&[("other", "x")]);
    let one = declared(&["name"]);
    let reason = "argument `other`: p::f has no such argument. It takes: name";

    let checked = check_arguments("p", "f", &one, &given).unwrap_err();
    let stepped = arguments_of_a_step("p", "f", &one, &given).unwrap_err();

    assert_eq!(checked.to_string(), reason);
    assert_eq!(stepped.to_string(), reason);
}

#[test]
fn a_value_still_to_fill_is_checked_against_its_declaration_at_the_step() {
    let _home = Home::new();
    let mut count = declared(&["count"]);
    count[0].kind = ArgumentType::Integer;
    let given = arguments(&[("count", "${COUNT}")]);

    assert_eq!(check_arguments("p", "f", &count, &given), Ok(()));
    let refused = arguments_of_a_step("p", "f", &count, &given).unwrap_err();
    assert_eq!(refused.reason, "it must be a whole number");
}

#[test]
fn a_path_that_a_plugin_declares_stays_in_the_folder_for_files() {
    let home = Home::new();
    let mut dump = declared(&["dump"]);
    dump[0].kind = ArgumentType::Path;

    let got = arguments_of_a_step("other", "f", &dump, &arguments(&[("dump", "a.dump")]));
    let expected = home.path(".tumult/files/a.dump").display().to_string();
    assert_eq!(got.unwrap()["dump"], expected);

    for value in ["../a.dump", "/etc/passwd"] {
        let given = arguments(&[("dump", value)]);
        assert!(
            check_arguments("other", "f", &dump, &given).is_err(),
            "{value}"
        );
        assert!(
            arguments_of_a_step("other", "f", &dump, &given).is_err(),
            "{value}"
        );
    }
    // A plugin with rules of its own binds its declared paths too.
    let mut both = declared(&["backup_path", "dump"]);
    both[1].kind = ArgumentType::Path;
    let given = arguments(&[("pg_database", "a"), ("dump", "/etc/passwd")]);
    let mut with_database = both.clone();
    with_database.extend(declared(&["pg_database"]));
    assert!(check_arguments("tumult-db-postgres", "f", &with_database, &given).is_err());
    // A text argument of that name in another plugin is not a path.
    let text = declared(&["dump"]);
    let given = arguments(&[("dump", "../a.dump")]);
    assert_eq!(arguments_of_a_step("other", "f", &text, &given), Ok(given));
}

/// A setting the operator names a program, an image or an output in reaches
/// the step by itself: a step does not start with the environment of
/// Tumult, so a setting missing from the list would be lost without a word.
#[test]
fn every_setting_of_the_operator_reaches_a_step() {
    let passed = tumult_spawn::environment::OPERATOR_SETTINGS;
    for rule in ARGUMENT_RULES {
        let settings: &[&str] = match &rule.bound {
            Bound::Operator(settings) => settings,
            Bound::Output { setting, .. } => std::slice::from_ref(setting),
            Bound::File => &[],
        };
        for setting in settings {
            assert!(passed.contains(setting), "{}: {setting}", rule.argument);
        }
    }
}

/// Each variable a rule leaves to the operator is a setting of the operator
/// that a step gets and that an experiment never sets: one list holds them.
#[test]
fn each_setting_an_argument_rule_names_is_on_the_one_list_of_settings_of_the_operator() {
    use tumult_spawn::environment::OPERATOR_SETTINGS;
    let named: Vec<&str> = ARGUMENT_RULES
        .iter()
        .flat_map(|rule| match rule.bound {
            Bound::Operator(settings) => settings.to_vec(),
            Bound::Output { setting, .. } => vec![setting],
            Bound::File => Vec::new(),
        })
        .chain([FILES_DIR])
        .collect();

    for name in named {
        assert!(
            OPERATOR_SETTINGS.contains(&name)
                || tumult_spawn::environment::SET_FOR_A_RUN.contains(&name),
            "{name}"
        );
    }
    assert_eq!(FILES_DIR, tumult_spawn::environment::FILES_DIR);
}

#[test]
fn the_arguments_that_only_an_operator_sets_are_the_images_of_the_tools() {
    let names = operator_setting_names("tumult-pumba");
    assert_eq!(names, ["pumba_image", "stress_image"]);
    assert!(operator_setting_names("tumult-process").is_empty());
}
