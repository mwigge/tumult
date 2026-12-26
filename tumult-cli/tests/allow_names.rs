//! `tumult tools allow-env`, `allow-secret-folder` and `allow-step-env`:
//! each writes one exact entry of the tool policy, with the rules of
//! `allow-step`, and refuses a name or a folder the policy may not hold.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::process::Output;

use lab::Lab;

/// `tumult tools <args>` in `lab`.
fn tools(lab: &Lab, args: &[&str]) -> Output {
    let mut all = vec!["tools"];
    all.extend_from_slice(args);
    lab.command(&all).output().expect("run tumult")
}

/// The policy file of the lab home; the default when there is none.
fn policy(lab: &Lab) -> tumult_core::tool_policy::PolicyFile {
    std::fs::read(lab.path(".tumult/tools.toon")).map_or_else(
        |_| tumult_core::tool_policy::PolicyFile::default(),
        |bytes| tumult_core::tool_policy::PolicyFile::from_bytes(&bytes).expect("a valid policy"),
    )
}

/// `output` failed and its error says `said`.
fn refused(output: &Output, said: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(said), "{stderr}");
}

#[test]
fn allow_env_writes_one_exact_name_once() {
    let lab = Lab::without_admin("up");

    let first = tools(&lab, &["allow-env", "SHOP_ZONE"]);
    let again = tools(&lab, &["allow-env", "SHOP_ZONE"]);

    assert!(first.status.success(), "{first:?}");
    assert!(again.status.success(), "{again:?}");
    let said = String::from_utf8_lossy(&first.stdout);
    assert!(said.contains("SHOP_ZONE under env_names"), "{said}");
    assert!(String::from_utf8_lossy(&again.stdout).contains("already"));
    assert_eq!(policy(&lab).env_names, ["SHOP_ZONE"]);
    let mode = std::fs::metadata(lab.path(".tumult/tools.toon"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// An admin writes why an entry is there. A command must not lose that.
#[test]
fn a_command_keeps_the_comments_of_the_policy_file() {
    let lab = Lab::without_admin("up");
    let path = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let was =
        "# Ask the shop team before a change\nenv_names[1]: SHOP_ZONE\nhttp_hosts[1]:\n  # the \
               shop\n  - \"127.0.0.1:8080\"\n";
    std::fs::write(&path, was).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    let output = tools(&lab, &["allow-env", "SHOP_NAME"]);

    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("# Ask the shop team before a change\nenv_names[2]: "),
        "{text}"
    );
    assert!(text.contains("# the shop\nhttp_hosts[1]: "), "{text}");
    assert_eq!(policy(&lab).env_names, ["SHOP_ZONE", "SHOP_NAME"]);
}

#[test]
fn allow_env_refuses_a_variable_of_a_service_and_a_pattern() {
    let lab = Lab::without_admin("up");

    refused(
        &tools(&lab, &["allow-env", "TUMULT_DAEMON_TOKEN"]),
        "a variable of Tumult, of a service of Tumult",
    );
    for name in [
        "TUMULT_MCP_WORKSPACE",
        "KRONIKA_ORG_FILE",
        "OTEL_EXPORTER_OTLP_LOGS_HEADERS",
    ] {
        refused(&tools(&lab, &["allow-env", name]), "a run never reads it");
    }
    refused(
        &tools(&lab, &["allow-env", "SHOP_*"]),
        "not the exact name of a variable",
    );
    assert!(policy(&lab).env_names.is_empty());
}

#[test]
fn allow_step_env_refuses_what_steers_a_program_or_what_tumult_sets() {
    let lab = Lab::without_admin("up");

    for (name, said) in [
        ("LD_PRELOAD", "steers the loader"),
        ("DYLD_INSERT_LIBRARIES", "steers the loader"),
        ("PATH", "steers the loader"),
        (
            "TUMULT_MCP_TOKEN",
            "a variable of Tumult, of a service of Tumult",
        ),
        ("TUMULTD_EXECUTION_BINDINGS", "a run never reads it"),
        ("HOME", "set for every step by Tumult"),
        ("TUMULT_PUMBA_IMAGE", "set for every step by Tumult"),
    ] {
        refused(&tools(&lab, &["allow-step-env", name]), said);
    }
    for name in ["KUBECONFIG", "DOCKER_HOST", "HTTPS_PROXY"] {
        let listed = tools(&lab, &["allow-step-env", name]);
        assert!(listed.status.success(), "{listed:?}");
        let said = String::from_utf8_lossy(&listed.stdout);
        assert!(said.contains(&format!("{name} under step_env")), "{said}");
    }

    assert_eq!(
        policy(&lab).step_env,
        ["KUBECONFIG", "DOCKER_HOST", "HTTPS_PROXY"]
    );
}

#[test]
fn allow_secret_folder_writes_the_real_folder_and_refuses_one_another_user_could_reach() {
    let lab = Lab::without_admin("up");
    let folder = lab.path("secrets");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&folder, lab.path("link")).unwrap();
    let open = lab.path("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    std::fs::write(lab.path("a-file"), "").unwrap();
    let text = |name: &str| lab.path(name).display().to_string();

    refused(
        &tools(&lab, &["allow-secret-folder", &text("open")]),
        "may be written by others",
    );
    refused(
        &tools(&lab, &["allow-secret-folder", &text("a-file")]),
        "is not a folder",
    );
    // Only Linux has /proc and /sys.
    #[cfg(target_os = "linux")]
    let kernel_places = ["/", "/dev", "/proc", "/sys"];
    #[cfg(not(target_os = "linux"))]
    let kernel_places = ["/", "/dev"];
    for kernel in kernel_places {
        refused(
            &tools(&lab, &["allow-secret-folder", kernel]),
            "the root or a file system of the kernel",
        );
    }
    let below_open = open.join("secrets");
    std::fs::create_dir(&below_open).unwrap();
    std::fs::set_permissions(&below_open, std::fs::Permissions::from_mode(0o700)).unwrap();
    refused(
        &tools(
            &lab,
            &["allow-secret-folder", &below_open.display().to_string()],
        ),
        "on the way to it may be written by others",
    );
    let listed = tools(&lab, &["allow-secret-folder", &text("link")]);

    assert!(listed.status.success(), "{listed:?}");
    let real = std::fs::canonicalize(&folder).unwrap();
    assert_eq!(policy(&lab).secret_sources, [real.display().to_string()]);
}

#[test]
fn allow_secret_folder_refuses_a_folder_of_the_system_a_home_or_one_that_holds_the_policy() {
    let lab = Lab::without_admin("up");
    let home = lab.path("");
    std::fs::create_dir_all(lab.path(".tumult/keys")).unwrap();

    // macOS has no /root and no /run, and keeps its homes in /Users.
    #[cfg(target_os = "linux")]
    let of_the_system = ["/root", "/run"];
    #[cfg(not(target_os = "linux"))]
    let of_the_system = ["/private", "/Users"];
    for folder in ["/etc", "/home", "/var"].into_iter().chain(of_the_system) {
        refused(
            &tools(&lab, &["allow-secret-folder", folder]),
            "a folder of the system as a whole",
        );
    }
    refused(
        &tools(&lab, &["allow-secret-folder", &home.display().to_string()]),
        "the home folder of a user",
    );
    for folder in [".tumult", ".tumult/keys"] {
        refused(
            &tools(
                &lab,
                &[
                    "allow-secret-folder",
                    &lab.path(folder).display().to_string(),
                ],
            ),
            "a file or a folder of Tumult itself",
        );
    }
    assert!(policy(&lab).secret_sources.is_empty());
}

/// While a system policy is there the CLI reads only it, so allow-env,
/// allow-step-env and allow-secret-folder refuse to write the file in the
/// home folder, as the other allow commands do, and name the file the CLI
/// reads.
#[test]
fn an_allow_name_command_refuses_the_home_file_a_system_policy_hides() {
    let lab = Lab::without_admin("up");
    let system = lab.path("etc/tools.toon");
    std::fs::create_dir_all(system.parent().unwrap()).unwrap();
    std::fs::write(&system, "http_hosts[1]: \"shop:5000\"\n").unwrap();
    let home_file = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(home_file.parent().unwrap()).unwrap();
    let folder = lab.path("secrets");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let folder = folder.display().to_string();

    let commands: [&[&str]; 3] = [
        &["tools", "allow-env", "SHOP_ZONE"],
        &["tools", "allow-step-env", "KUBECONFIG"],
        &["tools", "allow-secret-folder", &folder],
    ];
    for args in commands {
        let output = lab
            .command(&[args, &["--policy", home_file.to_str().unwrap()]].concat())
            .env("TUMULT_TEST_SYSTEM_POLICY", &system)
            .output()
            .expect("run tumult");

        refused(
            &output,
            &format!("the CLI reads the tool policy {}", system.display()),
        );
        assert!(!home_file.exists(), "{args:?}: the home file was written");
    }
}
