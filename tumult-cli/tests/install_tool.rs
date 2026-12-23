//! `tumult tools install`, the environment of a run on the CLI, and the dry
//! run, with the real binary and a stand-in package manager in the lab.
#![cfg(unix)]

mod lab;

use std::process::{Command, Output, Stdio};

use lab::Lab;
use tumult_test_utils::{until, PackageSystem};

const STRESS: &str = r#"title: stress
target:
  system: shop
  environment: lab
method[1]:
  - name: load-the-cpu
    activity_type: action
    provider:
      type: script
      plugin: tumult-stress
      function: cpu-stress
      arguments:
        workers: "1"
        timeout: "1"
"#;

/// A lab on a Debian that lacks `stress-ng`, whose user is root.
struct Host {
    lab: Lab,
    system: PackageSystem,
}

fn host() -> Host {
    let lab = Lab::without_admin("ok");
    let system = PackageSystem::make(&lab.path("system"), "debian");
    std::os::unix::fs::symlink("/usr/bin/dirname", system.programs().join("dirname")).unwrap();
    std::fs::write(lab.path("experiment.toon"), STRESS).unwrap();
    Host { lab, system }
}

impl Host {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.lab.command(args);
        command
            .env("TUMULT_TEST_SYSTEM_ROOT", self.system.root())
            .env("TUMULT_TEST_SYSTEM_PATH", self.system.programs())
            .stdin(Stdio::null());
        command
    }

    fn install(&self, args: &[&str]) -> (bool, String) {
        let args = [&["tools", "install"], args].concat();
        said(&self.command(&args).output().unwrap())
    }

    fn has_stress(&self) -> bool {
        self.system.programs().join("stress-ng").exists()
    }

    fn let_a_run_install_in(&self, environment: &str) {
        let policy = self.lab.path(".tumult/tools.toon");
        std::fs::create_dir_all(policy.parent().unwrap()).unwrap();
        std::fs::write(policy, format!("install_in[1]: {environment}\n")).unwrap();
    }
}

fn said(output: &Output) -> (bool, String) {
    let text = [&output.stdout[..], &output.stderr[..]].concat();
    (
        output.status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

const COMMAND: &str = "Command: apt-get update && apt-get install --yes --no-remove --no-install-recommends -- stress-ng";

#[test]
fn it_shows_the_command_and_installs_only_with_a_yes() {
    let host = host();
    let (passed, shown) = host.install(&["tumult-stress/cpu-stress", "--dry-run"]);
    assert!(passed, "{shown}");
    assert!(
        shown.contains("tumult-stress/cpu-stress needs: stress-ng"),
        "{shown}"
    );
    assert!(shown.contains(COMMAND), "{shown}");

    // No terminal and no --yes: a script did not say it.
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress"]);
    assert!(!passed);
    assert!(refused.contains("give --yes"), "{refused}");
    // A yes that a program wrote is none either.
    std::fs::write(host.lab.path("yes"), "y\n").unwrap();
    let mut piped = host.command(&["tools", "install", "tumult-stress/cpu-stress"]);
    piped.stdin(std::fs::File::open(host.lab.path("yes")).unwrap());
    let (passed, refused) = said(&piped.output().unwrap());
    assert!(!passed && refused.contains("give --yes"), "{refused}");
    assert!(host.system.calls().is_empty());

    // The package manager reads nothing of what the command was given.
    let mut piped = host.command(&["tools", "install", "tumult-stress/cpu-stress", "--yes"]);
    piped.stdin(std::fs::File::open(host.lab.path("yes")).unwrap());
    let (passed, done) = said(&piped.output().unwrap());
    let input = std::fs::read_to_string(host.system.root().join("input")).unwrap();
    assert_eq!(input, "");
    assert!(passed, "{done}");
    assert!(done.contains("Installed stress-ng 1.2.3-test"), "{done}");
    assert!(host.has_stress());

    let calls = host.system.calls().len();
    let (passed, again) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(passed && again.contains("Nothing to install"), "{again}");
    assert_eq!(host.system.calls().len(), calls);
}

#[test]
fn without_the_rights_it_prints_the_command_and_starts_nothing() {
    let host = host();
    host.system.write("uid", "1000");
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(!passed);
    assert!(
        refused.contains(
            "With the rights, run: apt-get update && apt-get install --yes --no-remove --no-install-recommends -- stress-ng"
        ),
        "{refused}"
    );
    host.system.write("uid", "0");
    host.system.write("read-only", "");
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(
        !passed && refused.contains("this image does not hold"),
        "{refused}"
    );
    assert!(host.system.calls().is_empty());
}

#[test]
fn a_tool_with_no_package_says_where_to_get_it() {
    let host = host();
    let (passed, refused) = host.install(&["k6", "--yes"]);
    assert!(!passed);
    assert!(refused.contains("https://grafana.com/docs/k6"), "{refused}");
    for unknown in ["stress-ng", "--", "x; reboot", "tumult-stress/none"] {
        let (passed, refused) = host.install(&["--yes", "--", unknown]);
        assert!(!passed, "{unknown}: {refused}");
    }
    assert!(host.system.calls().is_empty());
}

#[test]
fn a_failed_install_and_a_program_that_does_not_come_are_errors() {
    let host = host();
    host.system.write("fails", "E: \u{1b}[31mno such package\n");
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(!passed);
    assert!(
        refused.contains("the package manager apt failed"),
        "{refused}"
    );
    assert!(refused.contains("no such package"), "{refused}");
    host.system.remove("fails");
    host.system.write("gives/stress-ng", "other\n");
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(!passed);
    assert!(refused.contains("still needs: stress-ng"), "{refused}");
    assert!(
        refused.contains("Installed stress-ng 1.2.3-test"),
        "{refused}"
    );
}

/// What an install put there before it broke is told, by the command and by
/// a run.
#[test]
fn an_install_that_breaks_half_way_names_what_is_there() {
    let host = host();
    host.system.write("half", "stress-ng");
    host.system.write("fails", "E: no\n");
    let (passed, refused) = host.install(&["tumult-stress/cpu-stress", "--yes"]);
    assert!(!passed);
    assert!(
        refused.contains("Installed stress-ng 1.2.3-test"),
        "{refused}"
    );
    assert!(
        refused.contains("the package manager apt failed"),
        "{refused}"
    );

    host.system.remove("installed/stress-ng");
    host.let_a_run_install_in("lab");
    let mut command = host.command(&["run", "experiment.toon", "--no-ingest"]);
    let (passed, refused) = said(&command.env("TUMULT_ENVIRONMENT", "lab").output().unwrap());
    assert!(!passed);
    assert!(
        refused.contains("Installed for this run: stress-ng 1.2.3-test with apt"),
        "{refused}"
    );
}

#[test]
fn an_interrupt_ends_the_package_manager() {
    tumult_test_utils::take_interrupts();
    let host = host();
    host.system.write("slow", "");
    let mut child = host
        .command(&["tools", "install", "tumult-stress/cpu-stress", "--yes"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(until(
        || host.system.started() || !matches!(child.try_wait(), Ok(None))
    ));
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let (passed, text) = said(&child.wait_with_output().unwrap());
    host.system.remove("slow");
    assert!(!passed);
    assert!(
        text.contains("the install of the packages was stopped"),
        "{text}"
    );
    assert!(!host.has_stress());
}

#[test]
fn a_run_installs_only_when_the_operator_names_a_listed_environment() {
    let host = host();
    host.let_a_run_install_in("lab");
    // The file names the environment lab, and that decides nothing.
    let run = ["run", "experiment.toon", "--no-ingest"];
    let (passed, refused) = said(&host.command(&run).output().unwrap());
    assert!(!passed);
    assert!(
        refused.contains("Install it with: tumult tools install tumult-stress/cpu-stress"),
        "{refused}"
    );

    let shown = "Programs: package stress-ng: apt installs it before the first step, for \
                 tumult-stress/cpu-stress";
    for args in [
        &["run", "experiment.toon", "--dry-run"][..],
        &["validate", "experiment.toon"][..],
    ] {
        let mut command = host.command(args);
        let (passed, text) = said(&command.env("TUMULT_ENVIRONMENT", "lab").output().unwrap());
        assert!(passed && text.contains(shown), "{text}");
    }
    assert!(host.system.calls().is_empty());

    let mut command = host.command(&[&run[..], &["--journal-path", "journal.toon"]].concat());
    let output = command.env("TUMULT_ENVIRONMENT", "lab").output().unwrap();
    assert!(output.status.success(), "{:?}", said(&output));
    let packages = host.lab.journal(&output).tool_policy.unwrap().packages;
    assert_eq!(packages[0].name, "stress-ng");
}

#[test]
fn a_policy_that_lists_production_refuses_every_run() {
    let host = host();
    host.let_a_run_install_in("prod-eu");
    let mut command = host.command(&["run", "experiment.toon", "--no-ingest"]);
    let (passed, refused) = said(
        &command
            .env("TUMULT_ENVIRONMENT", "prod-eu")
            .output()
            .unwrap(),
    );
    assert!(!passed);
    assert!(refused.contains("counts as production"), "{refused}");
    assert!(host.system.calls().is_empty());
}

#[test]
fn a_person_who_waits_for_another_install_is_told_so() {
    let host = host();
    let lock = host.system.lock();
    let output = std::thread::scope(|scope| {
        let mut waits = host.command(&["tools", "install", "tumult-stress/cpu-stress", "--yes"]);
        let waits = scope.spawn(move || waits.output().unwrap());
        // sleep: the command has to find the lock taken; it goes on after it
        std::thread::sleep(std::time::Duration::from_secs(3));
        drop(lock);
        waits.join().unwrap()
    });
    let (passed, text) = said(&output);
    assert!(passed, "{text}");
    assert!(
        text.contains("another install of Tumult holds the lock"),
        "{text}"
    );
}

/// A script of a package writes files as root: others may not write them,
/// whatever the umask of the person is.
#[test]
fn the_umask_of_the_person_does_not_reach_the_package_manager() {
    for umask in ["000", "077"] {
        let host = host();
        let direct = host.command(&["tools", "install", "tumult-stress/cpu-stress", "--yes"]);
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", &format!("umask {umask}; exec \"$@\""), "sh"])
            .arg(direct.get_program())
            .args(direct.get_args())
            .current_dir(direct.get_current_dir().unwrap())
            .stdin(Stdio::null());
        for (name, value) in direct.get_envs() {
            match value {
                Some(value) => shell.env(name, value),
                None => shell.env_remove(name),
            };
        }
        let (passed, text) = said(&shell.output().unwrap());
        assert!(passed, "{text}");
        let got = std::fs::read_to_string(host.system.root().join("umask")).unwrap();
        assert_eq!(got.trim(), "0022", "{umask}");
    }
}
