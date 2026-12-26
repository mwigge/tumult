//! The programs that a `run_tool` step needs on its remote host, looked for
//! there before the first step. Tumult installs nothing on a remote host.

use tokio_util::sync::CancellationToken;
use tumult_core::sync_bridge::sync_await;
use tumult_core::tool_policy::{Place, SERVICE_ONLY};
use tumult_core::types::{Experiment, Provider};
use tumult_plugin::native::NativeArgs;
use tumult_plugin::packages::Manager;
use tumult_ssh::RemoteLack;

/// Refuse the plan of `experiment` when the host of one of its `run_tool`
/// steps answers and lacks a program of its tool. A host that can not be
/// reached now is told in the log, and its step fails when it starts.
///
/// # Errors
///
/// The places, the tools, the programs, and the command to run there. It
/// holds no value of a step.
pub(crate) fn check(
    experiment: &Experiment,
    stop: Option<&CancellationToken>,
) -> Result<(), String> {
    let mut asked: Vec<&NativeArgs> = Vec::new();
    let mut reasons = Vec::new();
    for (place, provider) in Place::providers_of(experiment) {
        let Provider::Native {
            plugin,
            function,
            arguments,
        } = provider
        else {
            continue;
        };
        if plugin != "tumult-ssh" || function != tumult_ssh::RUN_TOOL {
            continue;
        }
        if asked.contains(&arguments) {
            continue;
        }
        asked.push(arguments);
        let question = async {
            tokio::select! {
                said = tumult_ssh::missing_on_the_host(arguments) => Some(said),
                () = crate::fired(stop) => None,
            }
        };
        match sync_await(question) {
            None => return Err("stopped before the first step".into()),
            Some(Ok(lack)) if lack.missing.is_empty() => {}
            Some(Ok(lack)) => reasons.push(in_words(&place, arguments, &lack)),
            Some(Err(error)) => tracing::warn!(
                name: "tool.remote_programs.unknown",
                target: SERVICE_ONLY,
                { step = %place, error.message = %error },
                "a remote host could not be asked for the programs of its tool"
            ),
        }
    }
    if reasons.is_empty() {
        return Ok(());
    }
    Err(reasons.join("; "))
}

/// What the remote host of the step at `place` lacks, and the command that
/// installs it there. The host names its system; the command is of Tumult.
fn in_words(place: &Place, arguments: &NativeArgs, lack: &RemoteLack) -> String {
    let text = |name: &str| {
        arguments
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    };
    let mut words = format!(
        "{place} runs {}/{} on a remote host that does not hold {}. Tumult installs nothing on a \
         remote host",
        text("plugin"),
        text("function"),
        lack.missing.join(", ")
    );
    let Some(manager) = Manager::of_os_release(&lack.os_release) else {
        words.push_str(": install it there by hand");
        return words;
    };
    let order = crate::install::order_of(&lack.missing, manager);
    if !order.packages.is_empty() {
        words.push_str(". Run there as root: ");
        words.push_str(&manager.commands_in_words(&order.packages));
    }
    for sentence in &order.without {
        words.push_str(". ");
        words.push_str(sentence);
    }
    words
}
