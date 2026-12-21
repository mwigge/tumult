//! A tool policy file the operator names must be there: the server does
//! not start without it, and never takes another file in its place. Beside
//! the system file it would not rule, so the server does not start then
//! either.

mod support;

use std::io::Read as _;
use std::process::Stdio;
use std::time::Duration;

use support::{free_port, Server, Setup};

#[test]
fn the_server_does_not_start_when_the_named_tool_policy_file_is_missing() {
    let setup = Setup::new();
    let missing = setup.home.join("no-such-tools.toon");
    let missing = missing.to_str().expect("a path");

    let mut by_variable = setup.bare_server(&[("TUMULT_TOOL_POLICY", missing)]);
    let mut by_flag = Server::spawn(
        &setup.workspace,
        &setup.home,
        &setup.lake,
        &[],
        &["--tool-policy", missing],
    );

    for server in [&mut by_variable, &mut by_flag] {
        let ended = server.ended_within(Duration::from_secs(30));
        assert!(
            ended.is_some_and(|status| !status.success()),
            "the server started: {ended:?}"
        );
    }
}

#[test]
fn the_server_does_not_start_when_a_named_tool_policy_file_is_beside_the_system_file() {
    let setup = Setup::new();
    let system = setup.home.join("etc").join("tools.toon");
    std::fs::create_dir_all(system.parent().expect("a folder")).expect("the folder");
    std::fs::write(&system, "").expect("the system file");
    let named = setup.named_policy();
    let (port, health) = (free_port().to_string(), free_port().to_string());
    let http = [
        "--transport",
        "http",
        "--port",
        &port,
        "--health-port",
        &health,
    ];
    let system_text = system.to_str().expect("a path");

    for args in [&[][..], &http[..]] {
        let mut child = setup
            .command(&[("TUMULT_TEST_SYSTEM_POLICY", system_text)])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start tumult-mcp");
        let ended = support::ended_within(&mut child, Duration::from_secs(30));
        if ended.is_none() {
            child.kill().expect("stop the server");
        }
        let mut said = String::new();
        child
            .stderr
            .take()
            .expect("stderr")
            .read_to_string(&mut said)
            .expect("read stderr");

        assert!(
            ended.is_some_and(|status| !status.success()),
            "{args:?}: the server started: {ended:?} {said}"
        );
        assert!(said.contains(system_text), "{args:?}: {said}");
        assert!(
            said.contains(named.to_str().expect("a path")),
            "{args:?}: {said}"
        );
        assert!(said.contains("Only"), "{args:?}: {said}");
    }
}

/// The start line of a named file that is not taken names the file and the
/// rule, and no word of the file.
#[test]
fn the_start_line_of_a_named_file_that_is_not_taken_holds_no_word_of_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let setup = Setup::new();
    let named = setup.named_policy();
    std::fs::create_dir_all(named.parent().expect("a folder")).expect("the folder");
    std::fs::write(&named, "secret_word: 1\n").expect("the named file");
    std::fs::set_permissions(&named, std::fs::Permissions::from_mode(0o600)).expect("the mode");

    let mut child = setup
        .command(&[("TUMULT_LOG_FORMAT", "json")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start tumult-mcp");
    let ended = support::ended_within(&mut child, Duration::from_secs(30));
    if ended.is_none() {
        child.kill().expect("stop the server");
    }
    let mut said = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut said)
        .expect("read stderr");

    let line = said
        .lines()
        .find(|line| line.contains("tool_policy.not_taken"))
        .unwrap_or_else(|| panic!("no start line: {said}"));
    assert!(
        line.contains("the tool policy file the operator names is not valid"),
        "{line}"
    );
    assert!(line.contains(&named.display().to_string()), "{line}");
    assert!(!said.contains("secret_word"), "{said}");
}
