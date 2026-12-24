//! A script plugin runs from a private copy of the bytes that were
//! checked: a plugin of an admin folder only with the digest the policy
//! lists, a change to the source during the run does nothing, and the
//! private folder is gone when the run ends.
#![cfg(unix)]

mod policy;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{run_experiment, ActivityExecutor, RunConfig};
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

/// Write the plugin `admin-plugin` into `folder`: its action prints the
/// word `word` and writes the marker it is given.
fn write_plugin(folder: &Path, word: &str) {
    for (name, content) in [
        (
            "plugin.toon",
            "name: admin-plugin\nversion: 0.1.0\ndescription: A plugin of the admin\n\
             actions[1]:\n  - name: say\n    script: actions/say.sh\n    \
             description: Print a word\n    programs[4]: cat,dirname,ln,touch\n    arguments[1]:\n      \
             - name: marker\n        type: text\nprobes[0]:\n"
                .to_string(),
        ),
        (
            "actions/say.sh",
            format!(
                "[ -z \"$TUMULT_MARKER\" ] || touch \"$TUMULT_MARKER\" || exit 1\necho {word}\n"
            ),
        ),
    ] {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
}

fn say(plugin: &str, marker: Option<&Path>) -> Activity {
    let arguments = marker
        .map(|marker| {
            HashMap::from([(
                "marker".to_string(),
                serde_json::Value::String(marker.display().to_string()),
            )])
        })
        .unwrap_or_default();
    Activity {
        name: "say-it".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: plugin.into(),
            function: "say".into(),
            arguments,
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    }
}

fn plan(steps: Vec<Activity>) -> Experiment {
    Experiment {
        title: "a plan of script steps".into(),
        method: steps,
        ..Experiment::default()
    }
}

/// A folder of the test, and a temp folder in it in which each private
/// copy of the test is made while the returned guard is held: the temp
/// folder of the process is one for all tests, so the guard is taken
/// first.
fn own_temp() -> (tempfile::TempDir, PathBuf, tumult_test_utils::EnvGuard) {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    env.set("TMPDIR", &temp);
    (dir, temp, env)
}

/// The folders in `temp`, where the private copy of a run is made.
fn private_folders(temp: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(temp)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("tumult-run-plugins-"))
        })
        .collect()
}

#[test]
fn a_tree_changed_after_allow_plugin_is_refused_with_its_name_both_digests_and_the_command() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "first");
    let executor_policy = policy::allowing_with_plugins(&[&folder], []);
    let listed = tumult_plugin::tree::folder_digest(&folder).unwrap();
    write_plugin(&folder, "second");
    let now = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let marker = dir.path().join("ran");

    let executor = tumult_exec::ProviderExecutor::new(executor_policy.clone(), HashMap::new());
    let outcome = executor.execute(&say("admin-plugin", Some(&marker)));
    let checked = tumult_exec::check::check_experiment(
        &plan(vec![say("admin-plugin", None)]),
        &HashMap::<String, String>::new(),
        &tumult_exec::policy::plugins_of(&executor_policy),
    )
    .unwrap_err()
    .to_string();

    // An executor names no folder of the host unless its process lets it:
    // the daemon and MCP do not.
    let reason = format!(
        "the plugin 'admin-plugin' of an admin folder changed: the tool policy lists the tree \
         {listed}, the folder now has {now}. An admin allows the new tree with: tumult tools \
         allow-plugin <folder>"
    );
    assert!(!outcome.success);
    assert_eq!(outcome.error.as_deref(), Some(reason.as_str()));
    assert!(checked.contains(&reason), "{checked}");
    assert!(!marker.exists(), "the changed script ran");
}

#[test]
fn a_link_in_the_tree_of_an_admin_plugin_refuses_it() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "first");
    let listed = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    std::fs::remove_file(folder.join("actions/say.sh")).unwrap();
    std::fs::write(dir.path().join("elsewhere.sh"), "echo elsewhere\n").unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("elsewhere.sh"),
        folder.join("actions/say.sh"),
    )
    .unwrap();

    let outcome = executor.execute(&say("admin-plugin", None));

    assert!(!outcome.success);
    let error = outcome.error.unwrap_or_default();
    let reason = format!(
        "the plugin of an admin folder with the tree {} may not be used; the log of the service \
         says why",
        &listed[..12]
    );
    assert!(error.contains(&reason), "{error}");
    assert!(
        !error.contains(&dir.path().display().to_string()),
        "{error}"
    );
}

/// The run reads the tree once, before its first step. A script changed
/// on disk after that is not the script that runs.
#[test]
fn a_file_changed_during_a_run_is_not_used() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "checked");
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    let step = say("admin-plugin", None);
    executor
        .clear_plan(&plan(vec![step.clone()]))
        .expect("the plan is cleared");

    write_plugin(&folder, "swapped");
    let outcome = executor.execute(&step);

    assert!(outcome.success, "{outcome:?}");
    assert_eq!(outcome.output.as_deref(), Some("checked"));
}

/// The private copy is checked again before each step: a copy that
/// changed is refused, and its script does not run.
#[test]
fn a_private_copy_changed_during_a_run_is_refused_before_the_step() {
    use std::os::unix::fs::PermissionsExt as _;
    let (dir, temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "checked");
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    let marker = dir.path().join("ran");
    let step = say("admin-plugin", Some(&marker));
    executor
        .clear_plan(&plan(vec![step.clone()]))
        .expect("the plan is cleared");
    let [private] = private_folders(&temp)
        .try_into()
        .expect("one private folder");
    let script = private.join("0/plugin/tree/actions/say.sh");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(&script, "touch \"$TUMULT_MARKER\"\n").unwrap();

    let outcome = executor.execute(&step);

    assert!(!outcome.success);
    let error = outcome.error.unwrap_or_default();
    assert!(
        error.starts_with("the private copy of the plugin 'admin-plugin' changed during the run")
            && error.ends_with("Changed: actions/say.sh"),
        "{error}"
    );
    assert!(!marker.exists(), "the changed copy ran");
}

/// A bundled plugin runs from the binary: its script and the shared
/// scripts it loads come from the private copy of the run.
#[test]
fn a_bundled_plugin_runs_from_the_private_copy_with_its_shared_scripts() {
    let (_dir, _temp, _env) = own_temp();
    let executor = policy::executor(&[]);
    let step = Activity {
        provider: Provider::Script {
            plugin: "tumult-process".into(),
            function: "process-exists".into(),
            arguments: HashMap::from([(
                "pid".to_string(),
                serde_json::Value::String(std::process::id().to_string()),
            )]),
            timeout_s: Some(10.0),
        },
        ..say("tumult-process", None)
    };

    let outcome = executor.execute(&step);

    assert!(outcome.success, "{outcome:?}");
    assert_eq!(outcome.output.as_deref(), Some("true"));
}

#[test]
fn the_private_copy_is_for_its_owner_only_and_no_file_of_it_may_be_written() {
    use std::os::unix::fs::PermissionsExt as _;
    let (_dir, temp, _env) = own_temp();
    let executor = policy::executor(&[]);
    let step = Activity {
        provider: Provider::Script {
            plugin: "tumult-process".into(),
            function: "process-exists".into(),
            arguments: HashMap::new(),
            timeout_s: Some(10.0),
        },
        ..say("tumult-process", None)
    };

    executor
        .clear_plan(&plan(vec![step]))
        .expect("the plan is cleared");

    let [private] = private_folders(&temp)
        .try_into()
        .expect("one private folder");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&private), 0o700);
    for folder in ["0", "0/plugin", "0/plugin/tree"] {
        assert_eq!(mode(&private.join(folder)), 0o700, "{folder}");
    }
    let copy = private.join("0/plugin/tree");
    assert!(copy.join("lib/validate.sh").is_file());
    let tree = tumult_plugin::tree::PluginTree::read(&copy).unwrap();
    for file in tree.files() {
        assert_eq!(mode(&copy.join(&file.path)) & 0o222, 0, "{}", file.path);
    }
}

/// The journal of a run records the origin and the digest of each plugin
/// the plan uses, next to the digest of the policy file.
#[test]
fn the_record_of_a_run_names_each_plugin_it_uses_with_its_origin_and_digest() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "checked");
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    let bundled = tumult_plugin::discovery::bundled();
    let process = bundled.find("tumult-process").unwrap();
    let mut steps = vec![say("admin-plugin", None), say("admin-plugin", None)];
    steps.push(Activity {
        provider: Provider::Script {
            plugin: "tumult-process".into(),
            function: "process-exists".into(),
            arguments: HashMap::new(),
            timeout_s: Some(10.0),
        },
        ..say("tumult-process", None)
    });

    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumult"),
    );

    let record = executor
        .clear_plan(&plan(steps))
        .expect("the plan is cleared")
        .expect("a record");

    // The log of the service keeps the folder the record leaves out.
    let shown = folder.display().to_string();
    let local = capture.local();
    let naming: Vec<_> = local
        .events
        .iter()
        .filter(|event| event.to_string().contains(&shown))
        .collect();
    assert!(
        !naming.is_empty(),
        "the log of the service names the folder"
    );
    for event in naming {
        assert_eq!(
            event["target"],
            tumult_core::tool_policy::SERVICE_ONLY,
            "{event}"
        );
    }
    for exported in capture.exported() {
        assert!(!exported.body.unwrap_or_default().contains(&shown));
    }
    assert_eq!(record.digest.len(), 64);
    let plugins: Vec<(&str, &str, &str)> = record
        .plugins
        .iter()
        .map(|p| (p.name.as_str(), p.origin.as_str(), p.tree_sha256.as_str()))
        .collect();
    // A test process, as the daemon and MCP, names no folder of the host.
    assert_eq!(
        plugins,
        [
            ("admin-plugin", "admin folder", digest.as_str()),
            ("tumult-process", "bundled", process.digest.as_str()),
        ]
    );
}

/// The private folder is gone when the run ends: after a run, a run whose
/// step failed and a run the tool policy refused.
#[test]
fn the_private_folder_is_gone_after_a_run_a_failed_run_and_a_refused_run() {
    let (dir, temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "checked");
    let fails = Activity {
        provider: Provider::Script {
            plugin: "admin-plugin".into(),
            function: "say".into(),
            arguments: HashMap::from([(
                "marker".to_string(),
                serde_json::Value::String(
                    dir.path().join("no/such/folder/mark").display().to_string(),
                ),
            )]),
            timeout_s: Some(10.0),
        },
        ..say("admin-plugin", None)
    };
    let refused = Activity {
        name: "not-allowed".into(),
        provider: Provider::Process {
            path: "true".into(),
            arguments: vec![],
            env: HashMap::new(),
            timeout_s: Some(5.0),
        },
        ..say("admin-plugin", None)
    };

    for (what, steps) in [
        ("a run", vec![say("admin-plugin", None)]),
        ("a failed run", vec![fails]),
        ("a refused run", vec![say("admin-plugin", None), refused]),
    ] {
        let executor: Arc<dyn ActivityExecutor> =
            Arc::new(policy::executor_with_plugins(&[&folder], &[]));

        let _ = run_experiment(
            &plan(steps),
            &executor,
            &Arc::new(ControlRegistry::new()),
            &RunConfig::without_policy_file(),
        );
        drop(executor);

        assert_eq!(private_folders(&temp), Vec::<PathBuf>::new(), "{what}");
    }
}

/// The listings of a process follow the tool policy: a new digest of a
/// folder reads its tree again. The tree of a digest is read once per
/// process; a run reads it itself and refuses a changed tree.
#[test]
fn the_listings_follow_the_digests_of_the_tool_policy() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "first");
    let policy = dir.path().join("tools.toon");
    let allow = |into: &Path| {
        let file = tumult_core::tool_policy::PolicyFile {
            allow_plugins: vec![policy::plugin_entry(&folder)],
            ..tumult_core::tool_policy::PolicyFile::default()
        };
        std::fs::write(into, file.to_toon().unwrap()).unwrap();
    };
    allow(&policy);
    tumult_exec::list_plugins_under(tumult_core::tool_policy::Reader::Service {
        operator: Some(policy.clone()),
    });

    let before = tumult_plugin::discovery::listed();
    write_plugin(&folder, "second");
    let changed = tumult_plugin::discovery::listed();
    allow(&policy);
    let allowed_again = tumult_plugin::discovery::listed();
    tumult_plugin::discovery::set_listed_admin_folders(Vec::new());

    let digest = |report: &tumult_plugin::discovery::DiscoveryReport| {
        report
            .find("admin-plugin")
            .map(|plugin| plugin.digest.clone())
    };
    let first = digest(&before).expect("listed before the change");
    assert_eq!(digest(&changed), Some(first.clone()));
    let second = tumult_plugin::tree::folder_digest(&folder).unwrap();
    assert_ne!(first, second);
    assert_eq!(digest(&allowed_again), Some(second));
}

/// A script that climbs out of its plugin folder with `..` stays in the
/// private folder of its run: the temp folder of the system is not
/// reached.
#[test]
fn a_script_that_climbs_three_folders_up_stays_in_the_private_folder_of_its_run() {
    let (dir, temp, _env) = own_temp();
    std::fs::write(temp.join("outside.txt"), "shared secret\n").unwrap();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "unused");
    std::fs::write(
        folder.join("actions/say.sh"),
        "cat \"$(dirname \"$0\")/../../../outside.txt\" 2>/dev/null; echo done\n",
    )
    .unwrap();
    let executor = policy::executor_with_plugins(&[&folder], &[]);

    let outcome = executor.execute(&say("admin-plugin", None));

    assert!(outcome.success, "{outcome:?}");
    assert_eq!(outcome.output.as_deref(), Some("done"));
}

/// An admin copy of a bundled plugin that changed after it was allowed
/// does not stop the bundled plugin: the check and the step take the
/// bundled plugin, as the listings and the judge do.
#[test]
fn a_changed_admin_copy_of_a_bundled_name_leaves_the_bundled_plugin_to_run() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("own-process");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: tumult-process\nversion: 0.1.0\ndescription: A copy\nactions[0]:\n\
         probes[1]:\n  - name: process-exists\n    script: actions/exists.sh\n    \
         description: Copy\n",
    )
    .unwrap();
    std::fs::write(folder.join("actions/exists.sh"), "echo copy\n").unwrap();
    let policy = policy::allowing_with_plugins(&[&folder], []);
    std::fs::write(folder.join("actions/exists.sh"), "echo changed\n").unwrap();
    let step = Activity {
        provider: Provider::Script {
            plugin: "tumult-process".into(),
            function: "process-exists".into(),
            arguments: HashMap::from([(
                "pid".to_string(),
                serde_json::Value::String(std::process::id().to_string()),
            )]),
            timeout_s: Some(10.0),
        },
        ..say("tumult-process", None)
    };
    let executor = tumult_exec::ProviderExecutor::new(policy.clone(), HashMap::new());

    let checked = tumult_exec::check::check_experiment(
        &plan(vec![step.clone()]),
        &HashMap::<String, String>::new(),
        &tumult_exec::policy::plugins_of(&policy),
    );
    let record = executor
        .clear_plan(&plan(vec![step.clone()]))
        .expect("the plan is cleared")
        .expect("a record");
    let outcome = executor.execute(&step);

    assert!(checked.is_ok(), "{checked:?}");
    assert!(outcome.success, "{outcome:?}");
    assert_eq!(outcome.output.as_deref(), Some("true"));
    assert_eq!(record.plugins[0].origin, "bundled");
}

/// A copy that can no longer be read at a step is named to a caller of the
/// daemon or MCP by its plugin: the step error in the journal holds no
/// path of the host, and the log of the service keeps the path.
#[test]
fn a_copy_broken_during_a_run_is_named_without_its_path_in_the_journal() {
    let (dir, temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "first");
    // The step puts a link into its own copy, so the next check of the
    // copy can not read it.
    std::fs::write(
        folder.join("actions/say.sh"),
        "d=$(dirname \"$0\"); [ -e \"$d/linked\" ] || ln -s /etc/hostname \"$d/linked\"; echo ok\n",
    )
    .unwrap();
    let executor: Arc<dyn ActivityExecutor> =
        Arc::new(policy::executor_with_plugins(&[&folder], &[]));
    let capture = tumult_otel::logging::testing::ExportCapture::start(
        &tumult_otel::logging::LogOptions::new("tumult"),
    );

    let journal = run_experiment(
        &plan(vec![say("admin-plugin", None), say("admin-plugin", None)]),
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    )
    .expect("the run ends");
    drop(executor);

    let error = journal.method_results[1].error.clone().unwrap_or_default();
    assert_eq!(
        error,
        "the private copy of the plugin 'admin-plugin' changed during the run; the log of the \
         service says how"
    );
    let shown = temp.display().to_string();
    let local = capture.local();
    let naming: Vec<_> = local
        .events
        .iter()
        .filter(|event| event.to_string().contains(&shown))
        .collect();
    assert!(!naming.is_empty(), "the log of the service names the copy");
    for event in naming {
        assert_eq!(
            event["target"],
            tumult_core::tool_policy::SERVICE_ONLY,
            "{event}"
        );
    }
}

/// A dry run asks which steps are under an entry of the admin: each by its
/// place, and none for a plan that is refused.
#[test]
fn a_step_of_an_admin_plugin_is_named_by_its_place_and_its_list() {
    let (dir, _temp, _env) = own_temp();
    let folder = dir.path().join("admin-plugin");
    write_plugin(&folder, "checked");
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    let bundled = Activity {
        provider: Provider::Native {
            plugin: "tumult-hold".into(),
            function: "noop".into(),
            arguments: HashMap::from([("text".to_string(), "x".into())]),
        },
        ..say("tumult-hold", None)
    };

    let steps = executor.admin_steps_of(&plan(vec![bundled, say("admin-plugin", None)]));
    let refused = executor.admin_steps_of(&plan(vec![
        say("admin-plugin", None),
        say("no-such-plugin", None),
    ]));

    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].place, tumult_core::tool_policy::Place::Method(1));
    assert_eq!(steps[0].entry.list, "allow_plugins");
    assert_eq!(refused, []);
}
