//! A tool policy file the operator names must be there: the server does
//! not start without it, and never takes another file in its place.

mod support;

use std::time::Duration;

use support::{Server, Setup};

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
