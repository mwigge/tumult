#![cfg(unix)]

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tumult_test_utils::{until, PackageSystem};

use super::install::{home_of_this_user, Output};
use super::system::{cleaned, is_a_safe_program, is_read_only, this_user, MOST_OUTPUT};
use super::*;

const GO_ON: Stop<'static> = &|| false;

fn a_system(family: &str) -> (tempfile::TempDir, PackageSystem, System) {
    let dir = tempfile::tempdir().unwrap();
    let made = PackageSystem::make(dir.path(), family);
    let system = System::made_in(dir.path().to_path_buf()).with_limits(Limits {
        whole: Duration::from_secs(12),
        grace: Duration::from_secs(1),
    });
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
    let kafka = "kafka-topics|kafka-topics.sh|docker|podman";
    assert_eq!(package_of_entry(kafka, Manager::Apk), Some("docker-cli"));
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
            "apt-get update && apt-get install --yes --no-remove --no-install-recommends -- stress-ng",
            "apk add --no-cache -- stress-ng",
            "dnf install --assumeyes --setopt=install_weak_deps=False -- stress-ng",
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
            "dpkg-query --show --showformat=${db:Status-Status} ${Version}\\n -- stress-ng",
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
            .install(manager, &["stress-ng"], || vec!["stress-ng"], GO_ON)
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
        // The version is asked before too: an install that breaks tells what
        // it put there.
        let mut calls = vec![version];
        calls.extend(shown.split(" && "));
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
            .install(manager, &["stress-ng"], || vec!["stress-ng"], GO_ON)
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
    assert_eq!(
        system.install(Manager::Apt, &[], Vec::new, GO_ON),
        Ok(vec![])
    );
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
        .install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], GO_ON)
        .unwrap_err();

    let InstallError::Failed("apt", status, output) = &error.why else {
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
        system.install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], GO_ON),
        Err(InstallError::NoManager("apt").into())
    );
}

#[test]
fn a_package_that_does_not_say_its_version_is_unknown() {
    let (dir, made, system) = a_system("debian");
    std::fs::remove_file(dir.path().join("usr/bin/dpkg-query")).unwrap();
    let installed = system
        .install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], GO_ON)
        .unwrap();
    assert_eq!(installed[0].version, "unknown");
    assert!(made.programs().join("stress-ng").exists());
    assert_eq!(Manager::Pacman.version_in("x", "\n  \n"), None);
    assert_eq!(
        Manager::Pacman
            .version_in("x", "x 1.0 extra\ny 2\n")
            .unwrap(),
        "1.0"
    );
    let dpkg = |line: &str| Manager::Apt.version_in("x", line);
    assert_eq!(dpkg("installed 1.0\n").unwrap(), "1.0");
    assert_eq!(dpkg("half-configured 1.0\n").unwrap(), "1.0");
    for gone in [
        "config-files 1.0\n",
        "not-installed \n",
        "installed \n",
        "1.0\n",
    ] {
        assert_eq!(dpkg(gone), None, "{gone}");
    }
    let long = Manager::Pacman.version_in("x", &"9".repeat(500)).unwrap();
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
        let started = Instant::now();

        let stopped = system.install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], &|| {
            made.is_held()
        });

        assert_eq!(stopped, Err(InstallError::Stopped.into()));
        assert!(!made.still_runs(), "stubborn: {stubborn}");
        // Held installs end by themselves after ten seconds.
        assert!(started.elapsed() < Duration::from_secs(8));
        let waited = started.elapsed() >= Duration::from_secs(1);
        assert!(waited || !stubborn, "it was killed at once");
        made.remove("slow");
        assert!(!made.programs().join("stress-ng").exists());
    }
}

#[test]
fn a_stop_that_came_before_starts_nothing() {
    let (_dir, made, system) = a_system("debian");
    let stopped = system.install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], &|| true);
    assert_eq!(stopped, Err(InstallError::Stopped.into()));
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
    assert!(is_a_safe_program(Path::new("/bin/sh"), 1));
    let (dir, _made, _system) = a_system("debian");
    let mine = dir.path().join("usr/bin/apt-get");
    let me = this_user();
    assert!(is_a_safe_program(&mine, me));
    assert!(!is_a_safe_program(&mine, me + 1), "another user owns it");
    assert!(!is_a_safe_program(Path::new("/no/such/program"), 0));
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
        let first = scope.spawn(|| system.install(Manager::Apt, &["stress-ng"], needed, GO_ON));
        assert!(
            until(|| made.started() || first.is_finished()),
            "the first install runs"
        );
        let second = scope.spawn(|| {
            system.install(Manager::Apt, &["stress-ng"], needed, &|| {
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
    let (_dir, made, system) = a_system("debian");
    let held = made.lock();
    let asked = AtomicBool::new(false);
    let stop = || asked.swap(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let waiting = scope
            .spawn(|| system.install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], &stop));
        let begun = Instant::now();
        assert!(until(|| {
            waiting.is_finished() || begun.elapsed() > Duration::from_secs(5)
        }));
        // A wait that no stop ends gets the lock, and the test ends.
        drop(held);
        assert_eq!(waiting.join().unwrap(), Err(InstallError::Stopped.into()));
    });
}

/// The client of Docker has no package of its own on each release of apt,
/// and on Arch. Its package there is the daemon, and an engine that Tumult
/// installs runs no container of the target.
#[test]
fn no_container_engine_is_installed_to_get_a_client() {
    for manager in [Manager::Apt, Manager::Pacman] {
        assert_eq!(package_of_entry("docker|podman", manager), None);
        assert_eq!(
            package_of_entry("kafka-topics|docker|podman", manager),
            None
        );
    }
    assert!(elsewhere("docker|podman")
        .unwrap()
        .contains("docs.docker.com/engine/install"));
    for row in rows() {
        for manager in Manager::ALL {
            let package = row.package(manager).unwrap_or_default();
            assert!(!["docker.io", "podman", "moby-engine"].contains(&package));
        }
    }
    assert_eq!(row("docker").unwrap().package(Manager::Pacman), None);
}

/// Replace the `apt-get` of the system in `dir`.
fn write_manager(dir: &Path, body: &str) {
    let script = format!("#!/bin/sh\n[ \"$1\" = update ] && exit 0\n{body}\n");
    tumult_test_utils::write_executable(dir.join("usr/bin/apt-get"), &script);
}

/// The leader ends when it is told to, and a child of its group does not,
/// as a script of a package may.
#[test]
fn a_stop_ends_a_child_that_outlives_the_package_manager() {
    let (dir, made, system) = a_system("debian");
    let pid = dir.path().join("child");
    let child = format!(
        "trap '' TERM; echo $$ > {0}.x; mv {0}.x {0}; i=0; while [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done",
        pid.display()
    );
    write_manager(
        dir.path(),
        &format!("sh -c \"{}\" &\nwait", child.replace('$', "\\$")),
    );
    let free = AtomicBool::new(false);
    let lives = || {
        let child: i32 = std::fs::read_to_string(&pid)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(child, 0) == 0 }
    };

    std::thread::scope(|scope| {
        let stopping = scope.spawn(|| {
            system.install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], &|| {
                pid.exists()
            })
        });
        assert!(until(|| pid.exists() || stopping.is_finished()));
        // The next install gets the lock when no process is left.
        let _lock = made.lock();
        free.store(!lives(), Ordering::SeqCst);
        assert_eq!(stopping.join().unwrap(), Err(InstallError::Stopped.into()));
    });

    assert!(free.load(Ordering::SeqCst), "the lock was free too early");
    assert!(!lives());
}

#[test]
fn only_an_agreed_package_is_installed() {
    let (_dir, made, system) = a_system("debian");
    let needed = || vec!["stress-ng", "redis-tools"];
    let refused = system.install(Manager::Apt, &["stress-ng"], needed, GO_ON);
    let refused = refused.unwrap_err();
    assert_eq!(refused, InstallError::NotAgreed("redis-tools").into());
    assert!(refused.why.to_string().contains("ask again"));
    assert_eq!(made.calls(), Vec::<String>::new());
    let one_less = system.install(
        Manager::Apt,
        &["stress-ng", "redis-tools"],
        || vec!["redis-tools"],
        GO_ON,
    );
    assert_eq!(one_less.unwrap().len(), 1);
}

#[test]
fn an_install_that_breaks_half_way_tells_what_it_put_there() {
    for stop in [false, true] {
        let (dir, made, system) = a_system("debian");
        let both = ["stress-ng", "redis-tools"];
        // It was there before, so this install did not bring it.
        made.write("installed/redis-tools", "");
        made.write("half", "stress-ng");
        made.write(if stop { "slow" } else { "fails" }, "E: no");

        let broken = system
            .install(Manager::Apt, &both, || both.to_vec(), &|| made.is_held())
            .unwrap_err();

        assert_eq!(broken.why == InstallError::Stopped, stop);
        assert_eq!(
            broken.installed,
            [Installed {
                package: "stress-ng",
                version: "1.2.3-test".into()
            }]
        );
        drop(dir);
    }
}

#[test]
fn an_install_ends_at_its_limit_and_says_what_took_the_time() {
    let (dir, made, _system) = a_system("debian");
    let short = |whole| {
        System::made_in(dir.path().to_path_buf()).with_limits(Limits {
            whole: Duration::from_secs(whole),
            grace: Duration::from_secs(1),
        })
    };
    let begun = Instant::now();
    let install = |whole| {
        short(whole)
            .install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], &|| {
                begun.elapsed() > Duration::from_secs(9)
            })
            .unwrap_err()
            .why
    };
    let lock = made.lock();
    let waited = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| install(0));
        let begun = Instant::now();
        assert!(until(
            || waiting.is_finished() || begun.elapsed() > Duration::from_secs(5)
        ));
        // A wait without a limit gets the lock, and the test ends.
        drop(lock);
        waiting.join().unwrap()
    });
    assert_eq!(waited, InstallError::Locked(0));
    assert!(waited
        .to_string()
        .starts_with("another install of Tumult holds the lock"));
    assert_eq!(made.calls(), Vec::<String>::new());

    made.write("slow", "");
    assert_eq!(install(1), InstallError::TimedOut("apt", 1));
    assert!(!made.still_runs());
    assert_eq!(Limits::default().whole, Duration::from_mins(15));
    assert_eq!(Limits::default().grace, Duration::from_secs(10));
}

#[test]
fn a_wait_for_another_install_is_told_once() {
    let (_dir, made, system) = a_system("debian");
    let lock = made.lock();
    let looks = std::sync::atomic::AtomicU32::new(0);
    let logs = std::thread::scope(|scope| {
        let begun = Instant::now();
        let looks = &looks;
        // A wait that no stop ends gets the lock, and the test ends.
        scope.spawn(move || {
            assert!(until(
                || looks.load(Ordering::SeqCst) > 3 || begun.elapsed() > Duration::from_secs(5)
            ));
            drop(lock);
        });
        tumult_otel::logging::testing::capture_json(tracing::Level::WARN, || {
            let stop = || looks.fetch_add(1, Ordering::SeqCst) == 3;
            let stopped = system.install(Manager::Apt, &[], Vec::new, &stop);
            assert_eq!(stopped, Err(InstallError::Stopped.into()));
        })
    });
    assert_eq!(logs.named("tool.package.waiting").len(), 1);
}

/// A program that everyone may open is no lock: any user could hold it.
#[test]
fn the_lock_is_a_file_that_only_its_owner_may_open() {
    let (dir, _made, system) = a_system("debian");
    let install = || system.install(Manager::Apt, &[], Vec::new, GO_ON);
    let program = std::fs::File::open(dir.path().join("usr/bin/apt-get")).unwrap();
    program.lock().unwrap();
    assert_eq!(install(), Ok(vec![]));
    let lock = dir.path().join("run/tumult-install.lock");
    let mode = std::fs::metadata(&lock).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let refused = || {
        let why = install().unwrap_err().why;
        assert!(matches!(why, InstallError::BadLock(_)), "{why}");
    };
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o644)).unwrap();
    refused();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::rename(&lock, &elsewhere).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &lock).unwrap();
    refused();
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    refused();
    std::fs::remove_dir(&lock).unwrap();
    let fifo = std::process::Command::new("mkfifo")
        .args(["-m", "600"])
        .arg(&lock)
        .status();
    assert!(fifo.unwrap().success());
    refused();

    // Homebrew does not run as root: its lock is its own program.
    let (dir, _made, system) = a_system("macos");
    let brew = system.install(Manager::Brew, &[], Vec::new, GO_ON);
    assert_eq!(brew, Ok(vec![]));
    assert!(!dir.path().join("run/tumult-install.lock").exists());
}

#[test]
fn a_package_manager_runs_in_the_root_folder_and_reads_nothing() {
    let (dir, _made, system) = a_system("debian");
    system
        .install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], GO_ON)
        .unwrap();
    let read = |file: &str| std::fs::read_to_string(dir.path().join(file)).unwrap();
    assert_eq!(read("folder").trim(), "/");
    assert_eq!(read("input"), "");
}

/// A folder of Homebrew belongs to a user, and a link in it can lead to any
/// program of root.
#[test]
fn a_program_in_a_folder_of_homebrew_is_no_other_manager() {
    let (dir, _made, system) = a_system("debian");
    std::fs::remove_file(dir.path().join("usr/bin/apt-get")).unwrap();
    for folder in ["home/linuxbrew/.linuxbrew/bin", "usr/local/bin"] {
        let folder = dir.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink("/usr/bin/env", folder.join("apt-get")).unwrap();
        assert_eq!(system.manager(), None);
    }
}

#[test]
fn the_output_on_disk_stays_small_and_its_end_is_kept() {
    let (dir, _made, system) = a_system("debian");
    let size = dir.path().join("size");
    write_manager(
        dir.path(),
        &format!(
            "i=0\nwhile [ $i -lt 8 ]; do head -c 1048576 /dev/zero; sleep 0.2; i=$((i+1)); done\n\
             wc -c < /proc/$$/fd/1 > {}\necho the end\nexit 3",
            size.display()
        ),
    );
    let broken = system
        .install(Manager::Apt, &["stress-ng"], || vec!["stress-ng"], GO_ON)
        .unwrap_err();
    assert!(
        broken.why.to_string().ends_with("the end"),
        "{}",
        broken.why
    );
    if cfg!(target_os = "linux") {
        let size: u64 = std::fs::read_to_string(size)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(size < 4 * 1024 * 1024, "{size} bytes on disk");
    }
}

#[test]
fn the_kept_output_is_the_end_of_all_that_was_written() {
    use std::io::Write as _;
    let mut output = Output::new().unwrap();
    output.file.write_all(b"small").unwrap();
    output.empty_when_full().unwrap();
    assert_eq!(output.file.metadata().unwrap().len(), 5);
    // One byte less than a full file, then a full one.
    let full = 1024 * 1024;
    output.file.write_all(&vec![b'a'; full - 6]).unwrap();
    output.empty_when_full().unwrap();
    assert_eq!(output.file.metadata().unwrap().len(), full as u64 - 1);
    output.file.write_all(b"a").unwrap();
    output.empty_when_full().unwrap();
    assert_eq!(output.file.metadata().unwrap().len(), 0);
    output.file.write_all(b"last").unwrap();
    let end = output.end().unwrap();
    assert_eq!(end.len(), 16 * 1024);
    assert!(end.ends_with("aaaalast") && !end.contains("small"));
}
