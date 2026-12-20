use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use tumult_test_utils::EnvGuard;

use super::*;
use crate::tool_policy::{PolicyFile, ToolPolicy};

const VALUE: &str = "value-of-the-server";

/// The policy of a service whose file lists `env_names` and
/// `secret_sources`, written in `dir`.
fn policy(dir: &Path, env_names: &[&str], secret_sources: &[&Path]) -> ToolPolicy {
    let file = PolicyFile {
        env_names: env_names.iter().map(ToString::to_string).collect(),
        secret_sources: secret_sources
            .iter()
            .map(|folder| folder.display().to_string())
            .collect(),
        ..PolicyFile::default()
    };
    let path = dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    ToolPolicy::load_first(&[path]).unwrap()
}

/// An experiment with `sources` as its configuration and secrets, whose one
/// step has `body` as the rest of its provider.
fn experiment(sources: &str, title: &str, body: &str) -> Experiment {
    crate::engine::parse_experiment(&format!(
        "title: \"{title}\"\n{sources}method[1]:\n  - name: a\n    activity_type: action\n    \
         provider:\n{body}"
    ))
    .unwrap()
}

/// A native step whose argument `value` is `text`.
fn argument(text: &str) -> String {
    format!(
        "      type: native\n      plugin: p\n      function: f\n      arguments:\n        \
         value: \"{text}\"\n"
    )
}

fn env_config(variable: &str) -> String {
    format!("configuration:\n  zone:\n    type: env\n    key: {variable}\n")
}

fn file_secret(path: &Path) -> String {
    format!(
        "secrets:\n  vault:\n    token:\n      type: file\n      path: {}\n",
        path.display()
    )
}

fn no_vars() -> HashMap<String, String> {
    HashMap::new()
}

/// The refusal of reading `experiment` as a service under `policy`.
fn refusal(experiment: &Experiment, policy: &ToolPolicy) -> SourcesRefusal {
    match read_sources(experiment, &no_vars(), policy) {
        Err(SourcesError::Refused(refusal)) => refusal,
        other => panic!("not refused: {:?}", other.map(|read| read.variables)),
    }
}

#[test]
fn a_service_reads_no_variable_the_operator_did_not_list() {
    let mut env = EnvGuard::lock();
    env.set("SOURCES_3C_ZONE", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let plan = experiment(
        &env_config("SOURCES_3C_ZONE"),
        "t",
        &argument("${config.zone}"),
    );

    let refused = refusal(&plan, &policy(dir.path(), &["SOURCES_3C_OTHER"], &[]));

    assert_eq!(
        refused.refused,
        [RefusedSource::Variable {
            name: ValueName::Config("zone".into()),
            variable: "SOURCES_3C_ZONE".into(),
            rule: SourceRule::VariableNotListed,
        }]
    );
    let said = refused.to_string();
    assert!(
        said.contains(crate::tool_policy::HOW_TO_ALLOW_ENV),
        "{said}"
    );
    assert!(!said.contains(VALUE), "{said}");
    assert!(
        said.contains(&SourceRule::VariableNotListed.to_string()),
        "{said}"
    );
    assert!(SourceRule::VariableNotListed
        .to_string()
        .contains("env_names"));
    assert_eq!(SourcesError::Refused(refused).to_string(), said);
}

#[test]
fn a_service_reads_a_variable_the_operator_listed_and_records_its_name() {
    let mut env = EnvGuard::lock();
    env.set("SOURCES_3C_ZONE", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let plan = experiment(
        &env_config("SOURCES_3C_ZONE"),
        "t",
        &argument("${config.zone}"),
    );
    let policy = policy(dir.path(), &["SOURCES_3C_ZONE"], &[]);

    let read = read_sources(&plan, &no_vars(), &policy).unwrap();

    assert_eq!(read.config["zone"], VALUE);
    assert_eq!(read.variables, ["SOURCES_3C_ZONE"]);
    assert!(read.files.is_empty());
    assert_eq!(host_read_of(&plan).variables, read.variables);
    assert!(host_read_of(&plan).files.is_empty());
}

#[test]
fn a_service_never_reads_a_variable_of_tumult_even_when_listed() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_DAEMON_TOKEN", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let plan = experiment(
        &env_config("TUMULT_DAEMON_TOKEN"),
        "t",
        &argument("${config.zone}"),
    );

    let refused = refusal(&plan, &policy(dir.path(), &["TUMULT_DAEMON_TOKEN"], &[]));

    assert!(matches!(
        refused.refused[..],
        [RefusedSource::Variable {
            rule: SourceRule::ServiceVariable,
            ..
        }]
    ));
}

#[test]
fn the_user_of_the_cli_reads_any_variable_of_their_own() {
    let mut env = EnvGuard::lock();
    env.set("SOURCES_3C_ZONE", VALUE);
    let plan = experiment(
        &env_config("SOURCES_3C_ZONE"),
        "${config.zone}",
        "      type: native\n      plugin: p\n      function: f\n",
    );

    let read = read_sources(
        &plan,
        &no_vars(),
        &ToolPolicy::without_file().on_seat(crate::tool_policy::Seat::Cli),
    )
    .unwrap();

    assert_eq!(read.config["zone"], VALUE);
    assert_eq!(read.variables, ["SOURCES_3C_ZONE"]);
}

#[test]
fn a_service_reads_a_secret_file_only_in_a_listed_folder() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let inside = folder.join("token");
    let outside = dir.path().join("token");
    for file in [&inside, &outside] {
        std::fs::write(file, format!("{VALUE}\n")).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let policy = policy(dir.path(), &[], &[&folder]);

    let reading = experiment(
        &file_secret(&inside),
        "t",
        &argument("${secrets.vault.token}"),
    );
    let read = read_sources(&reading, &no_vars(), &policy).unwrap();
    let refused = refusal(
        &experiment(
            &file_secret(&outside),
            "t",
            &argument("${secrets.vault.token}"),
        ),
        &policy,
    );

    assert_eq!(read.secrets["vault"]["token"], VALUE);
    assert_eq!(read.files, [inside.display().to_string()]);
    assert_eq!(host_read_of(&reading).files, read.files);
    assert_eq!(
        refused.refused,
        [RefusedSource::File {
            name: ValueName::Secret("vault".into(), "token".into()),
            rule: SourceRule::FileNotInFolder,
        }]
    );
    assert!(refused
        .to_string()
        .contains(crate::tool_policy::HOW_TO_ALLOW_SECRET_FOLDER));
}

/// The rule that keeps the file `make` leaves at `folder/token` from a
/// service that lists `folder`.
fn rule_for(make: impl FnOnce(&Path, &Path)) -> SourceRule {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let token = folder.join("token");
    make(dir.path(), &token);
    let refused = refusal(
        &experiment(
            &file_secret(&token),
            "t",
            &argument("${secrets.vault.token}"),
        ),
        &policy(dir.path(), &[], &[&folder]),
    );
    match refused.refused[..] {
        [RefusedSource::File { rule, .. }] => rule,
        _ => panic!("{refused}"),
    }
}

#[test]
fn a_link_out_of_a_secret_folder_is_not_read() {
    let rule = rule_for(|dir, token| {
        let target = dir.join("elsewhere");
        std::fs::write(&target, VALUE).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&target, token).unwrap();
    });
    assert_eq!(rule, SourceRule::FileNotReadable);
}

#[test]
fn a_secret_file_others_may_write_is_not_read() {
    for mode in [0o620, 0o602] {
        let rule = rule_for(|_, token| {
            std::fs::write(token, VALUE).unwrap();
            std::fs::set_permissions(token, std::fs::Permissions::from_mode(mode)).unwrap();
        });
        assert_eq!(rule, SourceRule::FileNotReadable, "{mode:o}");
    }
}

#[test]
fn a_fifo_a_folder_or_a_large_file_in_a_secret_folder_is_not_read() {
    let fifo = rule_for(|_, token| {
        let path = std::ffi::CString::new(token.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: the path is a valid C string; mkfifo has no other needs.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    });
    let folder = rule_for(|_, token| std::fs::create_dir(token).unwrap());
    let large = rule_for(|_, token| {
        let size = usize::try_from(crate::tool_policy::SECRET_FILE_CAP).unwrap() + 1;
        std::fs::write(token, "x".repeat(size)).unwrap();
        std::fs::set_permissions(token, std::fs::Permissions::from_mode(0o600)).unwrap();
    });
    assert_eq!(fifo, SourceRule::FileNotReadable);
    assert_eq!(folder, SourceRule::FileNotReadable);
    assert_eq!(large, SourceRule::FileNotReadable);
    assert_eq!(crate::tool_policy::SECRET_FILE_CAP, 64 * 1024);
}

#[test]
fn a_secret_file_of_the_largest_size_is_read_whole() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let secrets = dir.path().join("secrets");
    std::fs::create_dir(&secrets).unwrap();
    let token = secrets.join("token");
    let size = usize::try_from(crate::tool_policy::SECRET_FILE_CAP).unwrap();
    std::fs::write(&token, "x".repeat(size)).unwrap();
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
    let policy = policy(dir.path(), &[], &[&secrets]);
    let plan = experiment(
        &file_secret(&token),
        "t",
        &argument("${secrets.vault.token}"),
    );

    let read = read_sources(&plan, &no_vars(), &policy).unwrap();

    assert_eq!(read.secrets["vault"]["token"].len(), size);
}

#[test]
fn a_path_that_climbs_out_of_a_secret_folder_is_not_in_it() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let outside = dir.path().join("token");
    std::fs::write(&outside, VALUE).unwrap();
    let climbing = folder.join("..").join("token");

    let refused = refusal(
        &experiment(
            &file_secret(&climbing),
            "t",
            &argument("${secrets.vault.token}"),
        ),
        &policy(dir.path(), &[], &[&folder]),
    );

    assert!(matches!(
        refused.refused[..],
        [RefusedSource::File {
            rule: SourceRule::FileNotInFolder,
            ..
        }]
    ));
}

/// The fields refused when the placeholder of a listed variable stands in
/// the title `title` and in the step `body`.
fn misplaced_fields(title: &str, body: &str, vars: &HashMap<String, String>) -> Vec<String> {
    let mut env = EnvGuard::lock();
    env.set("SOURCES_3C_ZONE", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let policy = policy(dir.path(), &["SOURCES_3C_ZONE"], &[]);
    let plan = experiment(&env_config("SOURCES_3C_ZONE"), title, body);
    match read_sources(&plan, vars, &policy) {
        Ok(_) => Vec::new(),
        Err(SourcesError::Refused(refusal)) => refusal
            .refused
            .iter()
            .map(|refused| match refused {
                RefusedSource::Field { field, .. } => field.clone(),
                other => panic!("{other}"),
            })
            .collect(),
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_value_of_the_server_fills_a_step_argument_or_env_value_only() {
    let process = |key: &str, value: &str| {
        format!(
            "      type: process\n      path: /bin/true\n      arguments[1]: \"${{config.zone}}\"\n      \
             env:\n        \"{key}\": \"{value}\"\n"
        )
    };
    assert!(misplaced_fields("t", &argument("x ${config.zone}"), &no_vars()).is_empty());
    assert!(misplaced_fields("t", &process("ZONE", "${config.zone}"), &no_vars()).is_empty());
    assert_eq!(
        misplaced_fields("run ${config.zone}", &argument("v"), &no_vars()),
        ["the title"]
    );
    assert_eq!(
        misplaced_fields("t", &process("Z${config.zone}", "v"), &no_vars()),
        ["the key method[0].provider.env.Z${config.zone}"]
    );
    let in_path = "      type: process\n      path: \"/bin/${config.zone}\"\n";
    assert_eq!(
        misplaced_fields("t", in_path, &no_vars()),
        ["the field method[0].provider.path"]
    );
}

#[test]
fn a_placeholder_a_var_fills_or_an_escaped_one_holds_no_value_of_the_server() {
    let vars = HashMap::from([("config.zone".to_string(), "caller".to_string())]);
    assert!(misplaced_fields("run ${config.zone}", &argument("v"), &vars).is_empty());
    assert!(misplaced_fields("run $${config.zone}", &argument("v"), &no_vars()).is_empty());
    // The escape copies all up to its first `}`, a placeholder in it too.
    assert!(misplaced_fields("run $${${config.zone}}", &argument("v"), &no_vars()).is_empty());
}

#[test]
fn a_value_written_in_the_experiment_may_fill_any_field() {
    let dir = tempfile::tempdir().unwrap();
    let policy = policy(dir.path(), &[], &[]);
    let plan = experiment(
        "configuration:\n  label:\n    type: inline\n    value: blue\n",
        "run ${config.label} ${secrets.none.key} ${other}",
        &argument("v"),
    );

    let read = read_sources(&plan, &no_vars(), &policy).unwrap();

    assert_eq!(read.config["label"], "blue");
}

#[test]
fn every_refused_value_is_named_at_once_with_each_way_to_allow_it() {
    let mut env = EnvGuard::lock();
    env.set("SOURCES_3C_ZONE", VALUE);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("token");
    std::fs::write(&file, VALUE).unwrap();
    let sources = format!("{}{}", env_config("SOURCES_3C_ZONE"), file_secret(&file));
    let plan = experiment(&sources, "t", &argument("${secrets.vault.token}"));

    let said = refusal(&plan, &ToolPolicy::without_file()).to_string();

    assert_eq!(
        said,
        format!(
            "2 values of this server are refused for the run:\n  configuration 'zone' (variable \
             SOURCES_3C_ZONE): {}\n  secret 'vault.token' (its file): {}\n{}\n{}",
            SourceRule::VariableNotListed,
            SourceRule::FileNotInFolder,
            crate::tool_policy::HOW_TO_ALLOW_ENV,
            crate::tool_policy::HOW_TO_ALLOW_SECRET_FOLDER
        )
    );
}

#[test]
fn a_policy_file_lists_exact_names_and_folders_from_the_root() {
    let pattern = PolicyFile::from_bytes(b"env_names[1]: \"AWS_*\"\n").unwrap_err();
    assert!(pattern.contains("not the exact name"), "{pattern}");
    let step = PolicyFile::from_bytes(b"step_env[1]: \"DOCKER HOST\"\n").unwrap_err();
    assert!(step.contains("not the exact name"), "{step}");
    let relative = PolicyFile::from_bytes(b"secret_sources[1]: run/secrets\n").unwrap_err();
    assert!(relative.contains("not an absolute path"), "{relative}");
    let file = PolicyFile::from_bytes(
        b"env_names[1]: ZONE\nstep_env[1]: DOCKER_HOST\nsecret_sources[1]: /run/secrets\n",
    )
    .unwrap();
    assert_eq!(file.env_names, ["ZONE"]);
    assert_eq!(file.step_env, ["DOCKER_HOST"]);
}

#[test]
fn a_secret_file_on_a_way_another_user_may_write_is_not_read() {
    for mode in [0o777, 0o770, 0o1777] {
        let rule = rule_for(|_, token| {
            std::fs::write(token, VALUE).unwrap();
            std::fs::set_permissions(token, std::fs::Permissions::from_mode(0o600)).unwrap();
            let folder = token.parent().unwrap();
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
        });
        assert_eq!(rule, SourceRule::FileNotReadable, "{mode:o}");
    }
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let open = dir.path().join("open");
    let folder = open.join("secrets");
    std::fs::create_dir_all(&folder).unwrap();
    let token = folder.join("token");
    std::fs::write(&token, VALUE).unwrap();
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    let refused = refusal(
        &experiment(
            &file_secret(&token),
            "t",
            &argument("${secrets.vault.token}"),
        ),
        &policy(dir.path(), &[], &[&folder]),
    );
    assert!(
        matches!(
            refused.refused[..],
            [RefusedSource::File {
                rule: SourceRule::FileNotReadable,
                ..
            }]
        ),
        "{refused}"
    );
}

#[test]
fn a_secret_file_with_a_second_name_is_not_read() {
    let rule = rule_for(|_, token| {
        let first = token.with_file_name("first");
        std::fs::write(&first, VALUE).unwrap();
        std::fs::set_permissions(&first, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::hard_link(&first, token).unwrap();
    });
    assert_eq!(rule, SourceRule::FileNotReadable);
}

#[cfg(target_os = "linux")]
#[test]
fn a_secret_folder_that_is_a_file_system_of_the_kernel_is_not_read() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::os::unix::fs::symlink("/proc", &folder).unwrap();
    let file = PolicyFile {
        secret_sources: vec![folder.display().to_string()],
        ..PolicyFile::default()
    };
    let path = dir.path().join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    let refused = ToolPolicy::load_first(&[path]).unwrap_err().to_string();

    assert!(
        refused.contains("the root or a file system of the kernel"),
        "{refused}"
    );
}

#[test]
fn a_secret_folder_is_not_the_root_or_a_file_system_of_the_kernel() {
    for folder in [
        "/",
        "/proc",
        "/proc/1",
        "/sys",
        "/sys/kernel",
        "/dev",
        "/dev/shm",
    ] {
        let text = format!("secret_sources[1]: \"{folder}\"\n");
        let refused = PolicyFile::from_bytes(text.as_bytes()).unwrap_err();
        assert!(
            refused.contains("may not be a secret folder"),
            "{folder}: {refused}"
        );
    }
    for folder in [
        "/run/user/1000/secrets",
        "/etc/tumult/secrets",
        "/procfs",
        "/devices",
    ] {
        let text = format!("secret_sources[1]: \"{folder}\"\n");
        assert!(PolicyFile::from_bytes(text.as_bytes()).is_ok(), "{folder}");
    }
}

#[test]
fn a_policy_file_with_a_step_env_name_a_step_may_not_get_is_refused_with_its_line() {
    for name in [
        "LD_PRELOAD",
        "PATH",
        "TUMULT_DAEMON_TOKEN",
        "HOME",
        "TUMULT_MCP_WORKSPACE",
    ] {
        let text = format!("env_names[0]:\nstep_env[2]: HTTPS_PROXY,{name}\n");
        let refused = PolicyFile::from_bytes(text.as_bytes()).unwrap_err();
        assert!(refused.contains(name), "{refused}");
        assert!(refused.contains("line 2"), "{refused}");
    }
    let as_items = "env_names[1]: HOME\nstep_env[2]:\n  - HTTPS_PROXY\n  - HOME\n";
    let refused = PolicyFile::from_bytes(as_items.as_bytes()).unwrap_err();
    assert!(refused.starts_with("line 4: "), "{refused}");
    let taken = PolicyFile::from_bytes(b"step_env[2]: HTTPS_PROXY,KUBECONFIG\n").unwrap();
    assert_eq!(taken.step_env, ["HTTPS_PROXY", "KUBECONFIG"]);
}

#[test]
fn a_service_never_reads_a_variable_of_the_tumult_families() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let listed = [
        "TUMULT_MCP_WORKSPACE",
        "KRONIKA_ORG_FILE",
        "TUMULTD_EXECUTION_BINDINGS",
    ];
    let policy = policy(dir.path(), &listed, &[]);
    for name in listed {
        assert_eq!(
            policy.reads_variable(name),
            Err(SourceRule::ServiceVariable),
            "{name}"
        );
    }
}

#[test]
fn a_listed_folder_matches_a_secret_written_by_another_path_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let secrets = run.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    std::fs::write(secrets.join("token"), "same").unwrap();
    let alias = dir.path().join("var-run");
    std::os::unix::fs::symlink(&run, &alias).unwrap();
    let by_alias = alias.join("secrets");

    for (listed, written) in [
        (secrets.as_path(), by_alias.join("token")),
        (by_alias.as_path(), secrets.join("token")),
    ] {
        let policy = policy(dir.path(), &[], &[listed]);
        let read = read_sources(
            &experiment(&file_secret(&written), "t", &argument("x")),
            &no_vars(),
            &policy,
        );
        assert_eq!(
            read.map(|read| read.secrets["vault"]["token"].clone()).ok(),
            Some("same".to_string()),
            "{}",
            written.display()
        );
    }
}

#[test]
fn a_policy_file_that_lists_a_folder_of_the_system_or_of_tumult_is_not_taken() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");

    for (folder, said) in [
        ("/etc".to_string(), "a folder of the system as a whole"),
        ("/run".to_string(), "a folder of the system as a whole"),
        (
            dir.path().display().to_string(),
            "a file or a folder of Tumult itself",
        ),
    ] {
        let file = PolicyFile {
            secret_sources: vec![folder.clone()],
            ..PolicyFile::default()
        };
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        let refused = ToolPolicy::load_first(std::slice::from_ref(&path))
            .unwrap_err()
            .to_string();

        assert!(refused.contains(said), "{folder}: {refused}");
    }
}
