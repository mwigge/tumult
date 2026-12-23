//! `tumult tools install`: the packages of the programs one tool needs.

use anyhow::{anyhow, bail, Context, Result};

use tumult_exec::install::{for_a_person, missing_of_tool, order_of};
use tumult_plugin::packages::System;

/// How `tumult tools install` goes about it.
#[derive(Debug, Clone, Copy, Default)]
pub struct InstallOptions {
    /// Do not ask before the package manager starts.
    pub yes: bool,
    /// Show the packages and the command only.
    pub dry_run: bool,
}

/// Install the packages of the programs that `tool` needs and this machine
/// lacks. The names come from the table of Tumult and the sources are those
/// of the package manager. It never starts sudo and asks for no password.
///
/// # Errors
///
/// Returns an error when Tumult does not provide `tool`, no package holds a
/// program, this user may not install, the person says no, the package
/// manager fails, or a program is still missing after it.
pub async fn cmd_tools_install(tool: &str, options: InstallOptions) -> Result<()> {
    let policy = super::tool_policy()?;
    let missing = missing_of_tool(tool, &policy).map_err(anyhow::Error::msg)?;
    if missing.is_empty() {
        crate::outln!("Each program of {tool} is on this machine. Nothing to install.");
        return Ok(());
    }
    crate::outln!("{tool} needs: {}", missing.join(", "));
    let system = System::this();
    if system.is_read_only() {
        bail!(
            "this image does not hold the programs, and its file system is read-only, so nothing \
             can be installed here. Use an image that holds them"
        );
    }
    let manager = system.manager().context(
        "Tumult knows no package manager here: it uses apt, apk, dnf or pacman on Linux and \
         brew on macOS. Install the programs by hand",
    )?;
    let order = order_of(&missing, manager);
    for sentence in &order.without {
        crate::outln!("{sentence}");
    }
    if order.packages.is_empty() {
        bail!("no package of {} holds the programs", manager.name());
    }
    let command = manager.commands_in_words(&order.packages);
    crate::outln!(
        "Packages of {}: {}",
        manager.name(),
        order.packages.join(", ")
    );
    crate::outln!("Command: {command}");
    if options.dry_run {
        return Ok(());
    }
    if let Some(why) = system.lacks_rights(manager) {
        bail!("{why}. Nothing was installed. With the rights, run: {command}");
    }
    let stdin = std::io::stdin();
    let asks = std::io::IsTerminal::is_terminal(&stdin);
    let agreed = options.yes || (asks && says_yes(&mut stdin.lock())?);
    if !agreed {
        bail!("nothing was installed: say y when asked, or give --yes");
    }

    // Ctrl-C ends the package manager, which runs in a group of its own.
    let stop = tokio_util::sync::CancellationToken::new();
    let on_interrupt = stop.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_interrupt.cancel();
        }
    });
    crate::outln!("Installing...");
    let (named, under) = (tool.to_string(), policy.clone());
    let shown = order.packages;
    let (installed, why) = tokio::task::spawn_blocking(move || {
        for_a_person(&named, &under, (manager, &shown), &|| stop.is_cancelled())
    })
    .await?;
    for package in &installed {
        crate::outln!("Installed {} {}", package.name, package.version);
    }
    if let Some(why) = why {
        return Err(why.into());
    }
    let still = missing_of_tool(tool, &policy).map_err(anyhow::Error::msg)?;
    if still.is_empty() {
        crate::outln!("Each program of {tool} is there.");
        return Ok(());
    }
    Err(anyhow!(
        "{tool} still needs: {}. When a package put one in a folder that Tumult does not look \
         in, add that folder to step_path in the tool policy",
        still.join(", ")
    ))
}

/// Whether the person says yes. Anything else is a no.
fn says_yes(answer: &mut impl std::io::BufRead) -> Result<bool> {
    crate::out!("Run it? [y/N]: ");
    std::io::Write::flush(&mut std::io::stdout()).ok();
    let mut line = String::new();
    answer
        .read_line(&mut line)
        .context("can not read the answer")?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes" | "Yes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_yes_installs() {
        for (line, yes) in [
            ("y\n", true),
            ("Yes\n", true),
            ("\n", false),
            ("", false),
            ("n\n", false),
            ("yep\n", false),
        ] {
            assert_eq!(says_yes(&mut line.as_bytes()).unwrap(), yes, "{line:?}");
        }
    }
}
