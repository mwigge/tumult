#![cfg(unix)]

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use tumult_test_utils::{until, PackageSystem};

use super::install::home_of_this_user;
use super::system::{cleaned, is_a_safe_program, is_read_only, MOST_OUTPUT};
use super::*;

const GO_ON: Stop<'static> = &|| false;

fn a_system(family: &str) -> (tempfile::TempDir, PackageSystem, System) {
    let dir = tempfile::tempdir().unwrap();
    let made = PackageSystem::make(dir.path(), family);
    let system = System::made_in(dir.path().to_path_buf());
    (dir, made, system)
}

#[test]
fn every_program_a_bundled_tool_needs_has_a_row() {
    let bundled = crate::discovery::bundled();
    let mut lacking = BTreeSet::new();
    for plugin in &bundled.plugins {
        let actions = plugin.manifest.actions.iter().flat_map(|a| &a.programs);
        let probes = plugin.manifest.probes.iter().flat_map(|p| &p.programs);
        for entry in actions.chain(probes).filter(|entry| !entry.ends_with('?')) {
            lacking.extend(entry.split('|').filter(|name| row(name).is_none()));
        }
    }
    assert!(!bundled.plugins.is_empty());
    assert_eq!(lacking, BTreeSet::new());
}

#[test]
fn a_program_with_no_package_says_where_it_is_and_every_name_is_plain() {
    for row in rows() {
        assert!(crate::programs::is_plain_name(row.program), "{row:?}");
        for manager in Manager::ALL {
            match row.package(manager) {
                Some(name) => assert!(is_a_package_name(name), "{row:?}"),
                None => assert!(!row.elsewhere.is_empty(), "{row:?}"),
            }
        }
    }
    let mut programs: Vec<&str> = rows().iter().map(|row| row.program).collect();
    programs.dedup();
    assert_eq!(programs.len(), rows().len(), "a program has two rows");
    assert!(rows().len() > 40);
}

#[test]
fn each_manager_has_its_own_column() {
    let tc = |manager| row("tc").unwrap().package(manager);
    assert_eq!(
        Manager::ALL.map(tc),
        [
            Some("iproute2"),
            Some("iproute2-tc"),
            Some("iproute-tc"),
            Some("iproute2"),
            None
        ]
    );
    assert_eq!(
        TABLE.lines().next(),
        Some("program,apt,apk,dnf,pacman,brew,elsewhere")
    );
}

#[test]
fn an_entry_with_alternatives_gives_the_first_one_that_has_a_package() {
    let kafka = "kafka-topics|kafka-topics.sh|docker";
    assert_eq!(package_of_entry(kafka, Manager::Apt), Some("docker.io"));
    assert_eq!(package_of_entry(kafka, Manager::Pacman), Some("kafka"));
    assert_eq!(package_of_entry("k6", Manager::Apt), None);
    assert!(elsewhere("k6").unwrap().contains("grafana.com"));
    assert_eq!(package_of_entry("-x;reboot", Manager::Apt), None);
    assert_eq!(elsewhere("-x;reboot"), None);
    assert_eq!(elsewhere("stress-ng"), None);
}

#[test]
fn a_name_that_is_not_plain_never_gets_into_a_command() {
    for bad in [
        "",
        "-y",
        "a b",
        "a;b",
        "a/b",
        "./a.deb",
        "a=1",
        "a-",
        "a+",
        "A",
        "$(x)",
        "a\n",
        "https://x",
    ] {
        assert!(!is_a_package_name(bad), "{bad:?}");
        let made = std::panic::catch_unwind(|| Manager::Apt.commands(&[bad]));
        assert!(made.is_err(), "{bad:?}");
    }
    for good in [
        "stress-ng",
        "docker.io",
        "libstdc++6",
        "0install",
        "python@3.13",
    ] {
        assert!(is_a_package_name(good), "{good}");
    }
}

#[test]
fn a_command_takes_no_source_skips_no_check_and_removes_nothing() {
    let words = |manager: Manager| manager.commands_in_words(&["stress-ng"]);
    assert_eq!(
        Manager::ALL.map(words),
        [
            "apt-get update && apt-get install --yes --no-remove -- stress-ng",
            "apk add --no-cache -- stress-ng",
            "dnf install --assumeyes -- stress-ng",
            "pacman -S --needed --noconfirm -- stress-ng",
            "brew install --formula -- stress-ng",
        ]
    );
}

#[test]
fn the_family_of_the_system_names_its_package_manager() {
    for (text, manager) in [
        ("ID=debian\n", Some(Manager::Apt)),
        ("ID=ubuntu\nID_LIKE=debian\n", Some(Manager::Apt)),
        (
            "NAME=x\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
            Some(Manager::Apt),
        ),
        ("ID=alpine\n", Some(Manager::Apk)),
        ("ID=fedora\n", Some(Manager::Dnf)),
        (
            "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
            Some(Manager::Dnf),
        ),
        ("ID='almalinux'\nID_LIKE='centos'\n", Some(Manager::Dnf)),
        ("ID=arch\n", Some(Manager::Pacman)),
        ("ID=macos\n", Some(Manager::Brew)),
        ("ID=nixos\nVARIANT_ID=debian\n", None),
        ("", None),
    ] {
        assert_eq!(Manager::of_os_release(text), manager, "{text:?}");
    }
}

#[test]
fn a_manager_is_found_at_its_fixed_path_when_only_its_owner_may_write_it() {
    let (dir, _made, system) = a_system("debian");
    let program = dir.path().join("usr/bin/apt-get");
    let mode = |mode| {
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    assert_eq!(system.manager(), Some(Manager::Apt));
    for bad in [0o777, 0o775, 0o644] {
        mode(bad);
        assert_eq!(system.manager(), None, "{bad:o}");
    }
    mode(0o755);
    assert_eq!(system.manager(), Some(Manager::Apt));
    std::fs::remove_file(&program).unwrap();
    // The one of another family is there, and is not taken.
    assert!(dir.path().join("usr/bin/dnf").exists());
    assert_eq!(system.manager(), None);
    std::fs::create_dir(&program).unwrap();
    assert_eq!(system.manager(), None);
}

#[test]
fn only_root_installs_and_homebrew_refuses_root() {
    let (dir, made, root) = a_system("debian");
    made.write("uid", "1000\n");
    let person = System::made_in(dir.path().to_path_buf());

    for manager in [Manager::Apt, Manager::Apk, Manager::Dnf, Manager::Pacman] {
        assert_eq!(root.lacks_rights(manager), None);
        assert!(person.lacks_rights(manager).unwrap().contains("needs root"));
    }
    assert!(root
        .lacks_rights(Manager::Brew)
        .unwrap()
        .contains("not run as root"));
    assert_eq!(person.lacks_rights(Manager::Brew), None);
}

#[test]
fn a_system_is_read_only_when_its_file_system_is() {
    let (dir, made, system) = a_system("debian");
    assert!(!system.is_read_only());
    made.write("read-only", "");
    assert!(System::made_in(dir.path().to_path_buf()).is_read_only());
    assert!(!is_read_only(dir.path()));
    assert!(!is_read_only(Path::new("/no/such/folder")));
}

#[test]
fn an_install_runs_the_shown_commands_and_reads_the_version_on_each_system() {
    let versions = [
        (
            "debian",
            Manager::Apt,
            "dpkg-query --show --showformat=${Version}\\n -- stress-ng",
        ),
        (
            "alpine",
            Manager::Apk,
            "apk info --installed --verbose -- stress-ng",
        ),
        (
            "fedora",
            Manager::Dnf,
            "rpm --query --queryformat=%{VERSION}-%{RELEASE}\\n --whatprovides -- stress-ng",
        ),
        ("arch", Manager::Pacman, "pacman -Q -- stress-ng"),
        ("macos", Manager::Brew, "brew list --versions -- stress-ng"),
    ];
    for (family, manager, version) in versions {
        let (_dir, made, system) = a_system(family);
        assert_eq!(system.manager(), Some(manager));

        let installed = system
            .install(manager, || vec!["stress-ng"], GO_ON)
            .unwrap();

        assert_eq!(
            installed,
            [Installed {
                package: "stress-ng",
                version: "1.2.3-test".into()
            }],
            "{family}"
        );
        assert!(made.programs().join("stress-ng").exists());
        let shown = manager.commands_in_words(&["stress-ng"]);
        let mut calls: Vec<&str> = shown.split(" && ").collect();
        calls.push(version);
        assert_eq!(made.calls(), calls);
    }
}

#[test]
fn a_package_manager_gets_a_small_fixed_environment() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", "/of/the/caller")
        .set("APT_CONFIG", "/of/the/caller")
        .set("LD_PRELOAD_NOT", "x");
    for (family, manager, more) in [
        ("debian", Manager::Apt, vec!["DEBIAN_FRONTEND"]),
        (
            "macos",
            Manager::Brew,
            vec![
                "HOMEBREW_NO_ANALYTICS",
                "HOMEBREW_NO_ENV_HINTS",
                "HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK",
                "HOMEBREW_NO_INSTALL_CLEANUP",
            ],
        ),
        ("arch", Manager::Pacman, vec![]),
    ] {
        let (_dir, made, system) = a_system(family);
        system
            .install(manager, || vec!["stress-ng"], GO_ON)
            .unwrap();

        let got = made.environment();
        let names: BTreeSet<&str> = got
            .iter()
            .filter_map(|line| line.split_once('='))
            .map(|(name, _)| name)
            // The shell of the stand-in sets these itself.
            .filter(|name| !["PWD", "SHLVL", "_", "OLDPWD"].contains(name))
            .collect();
        let wanted: BTreeSet<&str> = ["PATH", "HOME", "LANG", "LC_ALL"]
            .into_iter()
            .chain(more)
            .collect();
        assert_eq!(names, wanted, "{family}");
        let path = format!(
            "PATH={}",
            tumult_spawn::environment::step_path().to_string_lossy()
        );
        assert!(got.contains(&path), "{got:?}");
        let home = got.iter().find(|line| line.starts_with("HOME=")).unwrap();
        assert!(home.starts_with("HOME=/"), "{home}");
        assert!(!got.join("\n").contains("/of/the/caller"), "{got:?}");
    }
}

#[test]
fn nothing_is_started_when_nothing_is_needed_any_more() {
    let (_dir, made, system) = a_system("debian");
    assert_eq!(system.install(Manager::Apt, Vec::new, GO_ON), Ok(vec![]));
    assert_eq!(made.calls(), Vec::<String>::new());
}

#[test]
fn a_failed_install_tells_the_end_of_the_output_without_control_characters() {
    let (_dir, made, system) = a_system("debian");
    let long = "x".repeat(40_000);
    made.write(
        "fails",
        &format!("{long}\u{1b}[31mE: no\u{7} such\u{202e} package\n"),
    );

    let error = system
        .install(Manager::Apt, || vec!["stress-ng"], GO_ON)
        .unwrap_err();

    let InstallError::Failed("apt", status, output) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(status, "exit status: 100");
    assert!(output.ends_with("[31mE: no such package"), "{output}");
    assert_eq!(output.chars().count(), MOST_OUTPUT);
    assert!(!made.programs().join("stress-ng").exists());
}

#[test]
fn the_output_keeps_its_lines_and_its_end() {
    assert_eq!(cleaned("  one\ntwo\r\n\n"), "one\ntwo");
    assert_eq!(cleaned("a\u{200b}b\u{2066}c\u{feff}d\u{e5}"), "abcd\u{e5}");
    let kept = cleaned(&format!("start{}", "y".repeat(MOST_OUTPUT)));
    assert_eq!(kept, "y".repeat(MOST_OUTPUT));
}

#[test]
fn a_package_manager_that_is_gone_is_an_error() {
    let (dir, _made, system) = a_system("debian");
    std::fs::remove_file(dir.path().join("usr/bin/apt-get")).unwrap();
    assert_eq!(
        system.install(Manager::Apt, || vec!["stress-ng"], GO_ON),
        Err(InstallError::NoManager("apt"))
    );
}

#[test]
fn a_package_that_does_not_say_its_version_is_unknown() {
    let (dir, made, system) = a_system("debian");
    std::fs::remove_file(dir.path().join("usr/bin/dpkg-query")).unwrap();
    let installed = system
        .install(Manager::Apt, || vec!["stress-ng"], GO_ON)
        .unwrap();
    assert_eq!(installed[0].version, "unknown");
    assert!(made.programs().join("stress-ng").exists());
    assert_eq!(Manager::version_in("x", "\n  \n"), None);
    assert_eq!(
        Manager::version_in("x", "x 1.0 extra\ny 2\n").unwrap(),
        "1.0"
    );
    let long = Manager::version_in("x", &"9".repeat(500)).unwrap();
    assert_eq!(long.len(), 100);
}

#[test]
fn a_stop_ends_the_package_manager_and_what_it_started() {
    for stubborn in [false, true] {
        let (_dir, made, system) = a_system("debian");
        made.write("slow", "");
        if stubborn {
            made.write("stubborn", "");
        }
        let started = std::time::Instant::now();

        let stopped = system.install(Manager::Apt, || vec!["stress-ng"], &|| made.is_held());

        assert_eq!(stopped, Err(InstallError::Stopped));
        let ended = (0..100).any(|_| {
            // sleep: the system takes a moment to clear a process that was killed
            std::thread::sleep(std::time::Duration::from_millis(50));
            !made.still_runs()
        });
        assert!(ended, "stubborn: {stubborn}");
        // Held installs end by themselves after ten seconds.
        assert!(started.elapsed() < std::time::Duration::from_secs(8));
        let waited = started.elapsed() >= std::time::Duration::from_secs(1);
        assert!(waited || !stubborn, "it was killed at once");
        made.remove("slow");
        assert!(!made.programs().join("stress-ng").exists());
    }
}

#[test]
fn a_stop_that_came_before_starts_nothing() {
    let (_dir, made, system) = a_system("debian");
    let stopped = system.install(Manager::Apt, || vec!["stress-ng"], &|| true);
    assert_eq!(stopped, Err(InstallError::Stopped));
    assert_eq!(made.calls(), Vec::<String>::new());
}

#[test]
fn the_home_is_the_one_the_system_lists_for_the_user() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", "/of/the/caller");
    let listed = std::process::Command::new("/bin/sh")
        .args(["-c", "eval \"echo ~$(id -un)\""])
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert_eq!(home_of_this_user(), Path::new(listed.trim()));
}

#[test]
fn a_program_of_root_is_safe_and_one_that_is_not_there_is_not() {
    assert!(is_a_safe_program(Path::new("/bin/sh")));
    assert!(!is_a_safe_program(Path::new("/no/such/program")));
}

#[test]
fn two_installs_at_once_start_one_package_manager() {
    let (_dir, made, system) = a_system("debian");
    made.write("slow", "");
    let waits = AtomicBool::new(false);
    let needed = || {
        if made.programs().join("stress-ng").exists() {
            return Vec::new();
        }
        vec!["stress-ng"]
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(|| system.install(Manager::Apt, needed, GO_ON));
        assert!(
            until(|| made.started() || first.is_finished()),
            "the first install runs"
        );
        let second = scope.spawn(|| {
            system.install(Manager::Apt, needed, &|| {
                waits.store(true, Ordering::SeqCst);
                false
            })
        });
        assert!(
            until(|| waits.load(Ordering::SeqCst) || second.is_finished()),
            "the second one waits"
        );
        assert!(!second.is_finished());
        made.remove("slow");
        assert_eq!(first.join().unwrap().unwrap().len(), 1);
        assert_eq!(second.join().unwrap(), Ok(vec![]));
    });
    let installs = made
        .calls()
        .iter()
        .filter(|c| c.contains("install"))
        .count();
    assert_eq!(installs, 1);
}

#[test]
fn a_stop_ends_the_wait_for_another_install() {
    let (dir, _made, system) = a_system("debian");
    let held = std::fs::File::open(dir.path().join("usr/bin/apt-get")).unwrap();
    held.lock().unwrap();
    let asked = AtomicBool::new(false);
    let stop = || asked.swap(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| system.install(Manager::Apt, || vec!["stress-ng"], &stop));
        let begun = std::time::Instant::now();
        assert!(until(|| {
            waiting.is_finished() || begun.elapsed() > std::time::Duration::from_secs(5)
        }));
        // A wait that no stop ends gets the lock, and the test ends.
        drop(held);
        assert_eq!(waiting.join().unwrap(), Err(InstallError::Stopped));
    });
}
