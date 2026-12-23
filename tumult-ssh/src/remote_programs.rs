//! Which programs of a `run_tool` step its remote host lacks, asked before
//! the first step of a run. It only looks: it installs nothing there.

use std::fmt::Write as _;

use tumult_plugin::native::{NativeArgs, NativeError};
use tumult_plugin::remote::quoted;

use crate::native::{build_config, bundled, check_run_tool, tool_of};
use crate::session::SshSession;

/// What starts the line of a program that is not there.
const LACKS: &str = "tumult-lacks ";

/// The most bytes of an answer: some numbers and the description of a
/// system.
const MOST_ANSWER: usize = 64 * 1024;

/// What a remote host lacks for one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteLack {
    /// The entries of the `programs` of the function that are not there, as
    /// the manifest writes them.
    pub missing: Vec<String>,
    /// The text of `/etc/os-release` of the host. The host wrote it.
    pub os_release: String,
}

/// Look on the host of the `run_tool` step with the arguments `args` for
/// each program its tool needs, on the `PATH` the tool gets there.
///
/// # Errors
///
/// Returns [`NativeError`] when the step is refused, or the host can not be
/// reached or does not answer.
pub async fn missing_on_the_host(args: &NativeArgs) -> Result<RemoteLack, NativeError> {
    check_run_tool(args, true)?;
    let (plugin, function, _) = tool_of(args)?;
    let programs = bundled(plugin)?
        .manifest
        .function(function)
        .map(|declared| declared.programs.to_vec())
        .unwrap_or_default();
    let session = SshSession::connect(build_config(args)?)
        .await
        .map_err(|e| NativeError::execution_context("SSH connect failed", e))?;
    let result = session
        .ask("sh -s", question(&programs).as_bytes(), MOST_ANSWER)
        .await
        .map_err(|e| NativeError::execution_context("SSH execute failed", e))?;
    let _ = session.close().await;
    Ok(answer(&programs, &result.stdout))
}

/// The program that asks for `programs`: it prints the number of each entry
/// that is not there, then the description of the system. An entry that
/// may be missing is not asked for.
fn question(programs: &[String]) -> String {
    let mut program = String::new();
    for (at, entry) in programs.iter().enumerate() {
        if entry.ends_with('?') {
            continue;
        }
        for name in entry.split('|') {
            let _ = write!(program, "command -v {} >/dev/null 2>&1 || ", quoted(name));
        }
        let _ = writeln!(program, "echo '{LACKS}{at}'");
    }
    program.push_str("cat /etc/os-release 2>/dev/null\nexit 0\n");
    program
}

/// What the host said in `output` of `programs`. It names an entry by its
/// number, so no word of the host is taken for the name of a program.
fn answer(programs: &[String], output: &str) -> RemoteLack {
    let missing = output
        .lines()
        .filter_map(|line| line.strip_prefix(LACKS)?.trim().parse::<usize>().ok())
        .filter_map(|at| programs.get(at).cloned())
        .collect();
    RemoteLack {
        missing,
        os_release: output
            .lines()
            .filter(|line| !line.starts_with(LACKS))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn a_shell_answers_with_each_entry_that_is_not_there() {
        let programs = entries(&[
            "sh",
            "no-such-a|sh",
            "no-such-b",
            "no-such-c?",
            "no-such-d|no-such-e",
        ]);
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &question(&programs)])
            .output()
            .unwrap();
        assert!(output.status.success());
        let said = answer(&programs, &String::from_utf8_lossy(&output.stdout));
        assert_eq!(said.missing, ["no-such-b", "no-such-d|no-such-e"]);
        assert!(!said.os_release.contains(LACKS));
    }

    #[test]
    fn a_name_with_odd_signs_stays_one_word_of_the_shell() {
        assert!(question(&entries(&["a'; reboot; '"]))
            .starts_with("command -v 'a'\\''; reboot; '\\''' >/dev/null"));
    }

    #[test]
    fn a_host_can_name_no_program_of_its_own() {
        let programs = entries(&["tc", "ip"]);
        let said = answer(
            &programs,
            "tumult-lacks 1\ntumult-lacks 7\ntumult-lacks evil\nID=debian\nNAME=x\n",
        );
        assert_eq!(said.missing, ["ip"]);
        assert_eq!(said.os_release, "ID=debian\nNAME=x");
    }
}
