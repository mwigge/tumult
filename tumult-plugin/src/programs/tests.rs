use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::*;

fn program(folder: &Path, name: &str, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let path = folder.join(name);
    std::fs::write(&path, "#!/bin/sh\n").expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
}

fn joined(folders: &[&Path]) -> OsString {
    std::env::join_paths(folders).expect("a path")
}

#[test]
fn a_plain_name_has_no_folder_and_no_option() {
    for good in ["docker", "kafka-topics.sh", "stress-ng", "["] {
        assert!(is_plain_name(good), "{good}");
    }
    for bad in ["", ".", "..", "/bin/sh", "bin/sh", "-x", "a\0b"] {
        assert!(!is_plain_name(bad), "{bad:?}");
    }
}

#[test]
fn a_program_is_the_first_runnable_file_of_that_name_on_the_path() {
    let first = tempfile::tempdir().expect("dir");
    let second = tempfile::tempdir().expect("dir");
    program(first.path(), "tool", 0o644);
    program(second.path(), "tool", 0o755);
    std::fs::create_dir(first.path().join("folder")).expect("dir");
    let path = joined(&[first.path(), second.path()]);
    assert_eq!(found_on("tool", &path), Some(second.path().join("tool")));
    assert_eq!(found_on("folder", &path), None);
    assert_eq!(found_on("other", &path), None);
    assert_eq!(found_on("../tool", &path), None);
    program(first.path(), "tool", 0o700);
    assert_eq!(found_on("tool", &path), Some(first.path().join("tool")));
}

#[test]
fn a_folder_of_the_path_that_is_not_absolute_is_not_read() {
    let here = tempfile::tempdir().expect("dir");
    program(here.path(), "tool", 0o755);
    let before = std::env::current_dir().expect("cwd");
    std::env::set_current_dir(here.path()).expect("cd");
    let found = found_on("tool", OsStr::new("."));
    std::env::set_current_dir(before).expect("cd");
    assert_eq!(found, None);
}

#[test]
fn a_program_is_looked_up_on_the_system_path_of_tumult() {
    let folder = tempfile::tempdir().expect("dir");
    let programs = ["sh".to_string(), "tumult-no-such-program".to_string()];

    assert_eq!(missing(&programs), ["tumult-no-such-program"]);
    link_programs(&programs, &folder.path().join("bin")).expect("links");
    assert!(folder.path().join("bin/sh").exists());
    assert_eq!(system_path(), tumult_spawn::environment::step_path());
}

#[test]
fn the_system_path_is_the_one_fixed_path_of_the_steps() {
    let path = system_path();
    assert!(std::env::split_paths(&path).all(|folder| folder.is_absolute()));
    assert!(std::env::split_paths(&path)
        .all(|folder| tumult_spawn::environment::STEP_PATH.contains(&folder.to_str().unwrap())));
}

#[test]
fn the_programs_of_a_step_are_looked_up_on_the_path_the_operator_lists() {
    let listed = tempfile::tempdir().expect("dir");
    program(listed.path(), "tool", 0o755);
    let folders = [listed.path().to_path_buf()];

    assert_eq!(
        path_of_the_steps(Some(&folders)),
        OsString::from(listed.path())
    );
    assert_eq!(path_of_the_steps(Some(&[])), system_path());
    assert_eq!(path_of_the_steps(None), system_path());
    assert!(missing_on(&["tool".to_string()], &path_of_the_steps(Some(&folders))).is_empty());
}

#[test]
fn an_entry_reads_its_alternatives_and_whether_it_may_be_missing() {
    let one = entry("dig|nslookup|host");
    assert_eq!(one.names, ["dig", "nslookup", "host"]);
    assert!(!one.optional);
    let other = entry("vm_stat?");
    assert_eq!(other.names, ["vm_stat"]);
    assert!(other.optional);
}

#[test]
fn the_link_folder_holds_the_programs_found_and_nothing_else() {
    let system = tempfile::tempdir().expect("dir");
    program(system.path(), "nslookup", 0o755);
    program(system.path(), "awk", 0o755);
    program(system.path(), "other", 0o755);
    let run = tempfile::tempdir().expect("dir");
    let folder = run.path().join("bin");
    let programs = [
        "awk".to_string(),
        "dig|nslookup".to_string(),
        "vm_stat?".to_string(),
    ];
    link_programs_on(&programs, &folder, system.path().as_os_str()).expect("links");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .expect("read")
        .map(|e| e.expect("entry").file_name().into_string().expect("text"))
        .collect();
    names.sort();
    assert_eq!(names, ["awk", "nslookup"]);
    let entry = std::fs::read_to_string(folder.join("awk")).expect("an entry");
    assert!(entry.starts_with("#!/bin/sh\n"), "{entry}");
    assert!(
        entry.ends_with(&format!(
            "exec '{}' \"$@\"\n",
            system.path().join("awk").display()
        )),
        "{entry}"
    );
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(&folder).expect("meta").permissions(),
    );
    assert_eq!(mode & 0o777, 0o700);
    // A second pass keeps the links it made.
    link_programs_on(&programs, &folder, system.path().as_os_str()).expect("links");
}

#[test]
fn an_entry_is_missing_when_none_of_its_names_is_there_and_it_may_not_be() {
    let system = tempfile::tempdir().expect("dir");
    program(system.path(), "nslookup", 0o755);
    let programs = [
        "dig|nslookup".to_string(),
        "stress-ng".to_string(),
        "vm_stat?".to_string(),
        "/bin/sh".to_string(),
        "ok|../x".to_string(),
    ];
    assert_eq!(
        missing_on(&programs, system.path().as_os_str()),
        ["stress-ng", "/bin/sh", "ok|../x"]
    );
}

#[test]
fn a_program_of_the_folder_runs_from_its_own_folder() {
    use std::os::unix::fs::PermissionsExt;
    let system = tempfile::tempdir().expect("dir");
    stand_in(
        system.path(),
        "where-am-i",
        "dirname \"$0\"\nprintf '%s\\n' \"$@\"",
    );
    let run = tempfile::tempdir().expect("dir");
    let folder = run.path().join("bin");
    let programs = ["where-am-i".to_string(), "dirname".to_string()];
    let path = std::env::join_paths([system.path(), Path::new("/usr/bin"), Path::new("/bin")])
        .expect("a path");

    link_programs_on(&programs, &folder, &path).expect("the folder");
    let output = start(
        std::process::Command::new(folder.join("where-am-i"))
            .args(["one word", "two"])
            .env("PATH", &folder)
            .stdout(std::process::Stdio::piped()),
    )
    .expect("run")
    .wait_with_output()
    .expect("output");

    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\none word\ntwo\n", system.path().display())
    );
    let mode = std::fs::metadata(folder.join("where-am-i"))
        .expect("the entry")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o500);
}

/// Start `command` as the steps of a run start their programs: while no
/// other program starts, and no entry is written.
fn start(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    tumult_spawn::alone(|| command.spawn())
}

/// Run `entry` with `PATH` set to `folder`. A run that has not ended after
/// a minute is stopped, and gives no exit code.
fn run_for_a_while(entry: &Path, folder: &Path) -> (Option<i32>, String, String) {
    let mut child = start(
        std::process::Command::new(entry)
            .env("PATH", folder)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()),
    )
    .expect("run");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while child.try_wait().expect("wait").is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().expect("stop");
            break;
        }
        // sleep: a child process has no event to wait on with a deadline.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let output = child.wait_with_output().expect("output");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A stand-in at `folder/name` with the script `body`.
fn stand_in(folder: &Path, name: &str, body: &str) -> PathBuf {
    tumult_test_utils::fake_bin(folder, name, body)
}

/// The lock that keeps the race below away: no entry is written while a
/// step starts its program.
#[test]
fn an_entry_is_written_only_when_no_program_starts() {
    let system = tempfile::tempdir().expect("dir");
    stand_in(system.path(), "tool", "exit 0");
    let run = tempfile::tempdir().expect("dir");
    let folder = run.path().join("bin");
    let path = system.path().as_os_str().to_owned();

    let writer = tumult_spawn::alone(|| {
        let to = folder.clone();
        let writer =
            std::thread::spawn(move || link_programs_on(&["tool".to_string()], &to, &path));
        // sleep: there is no event for a file that must stay absent; wait
        // past the time the entry would need to be written.
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            !folder.join("tool").exists(),
            "an entry was written while a program started"
        );
        writer
    });

    writer.join().expect("the writer").expect("the entry");
    assert!(folder.join("tool").exists());
}

/// The steps of two runs start at the same moment. A program that starts
/// while an entry of the other run is written would get a copy of the open
/// file, and the system starts no file that is open for writing: the step
/// would fail with "Text file busy".
#[test]
fn an_entry_starts_while_the_steps_of_other_runs_start_programs() {
    const RUNS: usize = 8;
    const STEPS: usize = 40;
    let system = tempfile::tempdir().expect("dir");
    stand_in(system.path(), "tool", "exit 0");
    let runs = tempfile::tempdir().expect("dir");
    let step = |name: String| -> std::io::Result<()> {
        let folder = runs.path().join(name);
        link_programs_on(&["tool".to_string()], &folder, system.path().as_os_str())?;
        start(&mut std::process::Command::new(folder.join("tool")))?.wait()?;
        Ok(())
    };

    let failed: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..RUNS)
            .map(|run| {
                let steps = move || (0..STEPS).map(move |n| format!("{run}-{n}"));
                scope.spawn(move || {
                    steps()
                        .filter_map(|name| step(name).err())
                        .map(|error| error.to_string())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        runs.into_iter()
            .flat_map(|run| run.join().expect("a run"))
            .collect()
    });

    assert_eq!(failed, Vec::<String>::new());
}

#[test]
fn a_program_that_starts_its_own_name_again_in_the_same_process_is_stopped() {
    let system = tempfile::tempdir().expect("dir");
    let real = stand_in(system.path(), "again", "exec again \"$@\"");
    let run = tempfile::tempdir().expect("dir");
    let folder = run.path().join("bin");
    link_programs_on(&["again".to_string()], &folder, system.path().as_os_str())
        .expect("the folder");

    let (code, _, stderr) = run_for_a_while(&folder.join("again"), &folder);

    assert_eq!(code, Some(126), "{stderr}");
    let named = format!("the program again at {}", real.display());
    assert!(stderr.contains(&named), "{stderr}");
}

#[test]
fn a_program_that_starts_its_own_name_in_a_new_process_runs() {
    let system = tempfile::tempdir().expect("dir");
    stand_in(
        system.path(),
        "nest",
        "if [ \"$1\" = inner ]; then echo inner; exit 0; fi\nnest inner\necho outer",
    );
    let run = tempfile::tempdir().expect("dir");
    let folder = run.path().join("bin");
    link_programs_on(&["nest".to_string()], &folder, system.path().as_os_str())
        .expect("the folder");

    let (code, stdout, stderr) = run_for_a_while(&folder.join("nest"), &folder);

    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, "inner\nouter\n");
}

#[cfg(target_os = "linux")]
#[test]
fn a_folder_on_a_mount_without_exec_is_told_from_one_where_a_file_may_run() {
    // Linux mounts /proc with noexec; the folder of this test runs programs.
    let run = tempfile::tempdir().unwrap();
    let probe = stand_in(run.path(), "probe", "exit 0");
    assert!(!files_may_run_in(Path::new("/proc/self")));
    assert_eq!(
        files_may_run_in(run.path()),
        start(&mut std::process::Command::new(probe))
            .and_then(|mut child| child.wait())
            .is_ok()
    );
}

#[test]
fn where_no_file_may_run_the_entry_of_a_program_is_a_link_to_it() {
    let tools = tempfile::tempdir().unwrap();
    let run = tempfile::tempdir().unwrap();
    let tool = stand_in(tools.path(), "tool", "echo from the tool: $1");
    let folder = run.path().join("programs");
    make_folder(&folder).unwrap();

    make_entries(
        &["tool".into(), "absent?".into()],
        &folder,
        &joined(&[tools.path()]),
        false,
    )
    .unwrap();

    let entry = folder.join("tool");
    assert_eq!(std::fs::read_link(&entry).unwrap(), tool);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    let (code, said, _) = run_for_a_while(&entry, run.path());
    assert_eq!(code, Some(0));
    assert!(said.starts_with("from the tool:"), "{said}");
}

#[cfg(unix)]
#[test]
fn the_folders_left_out_are_those_of_the_list_that_is_used() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = |name: &str, mode: u32| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    };
    let (open, closed) = (folder("open", 0o777), folder("closed", 0o755));

    let listed = left_out_of_the_path(Some(&[closed, open.clone()]));

    assert_eq!(listed, [open]);
    // With no list it is the real state of the system folders.
    let system: Vec<PathBuf> = tumult_spawn::environment::STEP_PATH
        .iter()
        .map(PathBuf::from)
        .collect();
    let system = tumult_spawn::environment::left_out(&system);
    assert_eq!(left_out_of_the_path(None), system);
    assert_eq!(left_out_of_the_path(Some(&[])), system);
}
