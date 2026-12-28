//! `connector` subcommand: the tools of the connectors file, and a check of
//! one. The rules, the client and the words of each problem are in
//! `tumult-connect`.

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use tumult_connect::{Access, Connector, Connectors, OutsideText};

/// `connector list`: one line for each tool of the file `file`, or of the
/// file the settings name.
///
/// # Errors
///
/// Returns why the file was not taken.
pub fn cmd_connector_list(file: Option<PathBuf>) -> Result<()> {
    let connectors = read(file)?;
    if connectors.all().is_empty() {
        crate::outln!("{} has no connector", connectors.path().display());
        return Ok(());
    }
    crate::outln!("Connectors in {}:", connectors.path().display());
    for connector in connectors.all() {
        crate::outln!();
        describe(connector);
    }
    Ok(())
}

/// `connector check`: reach the tool `name`, sign in, and print what the key
/// may read.
///
/// # Errors
///
/// Returns why the file was not taken, why the tool was not reached or did
/// not take the key, or what the key may not read.
pub async fn cmd_connector_check(name: &str, file: Option<PathBuf>) -> Result<()> {
    let connectors = read(file)?;
    let connector = connectors.find(name)?;
    describe(connector);
    crate::outln!("  least role  {}", connector.kind.least_role());
    let source = tumult_connect::open(connector);
    let checked = source
        .check()
        .await
        .with_context(|| format!("connector '{name}' does not work"))?;
    crate::outln!(
        "  signed in   yes, as {}{}",
        checked.signed_in_as,
        with_roles(&checked.roles)
    );
    let mut refused = Vec::new();
    for (feed, access) in &checked.feeds {
        let feed = feed.name();
        match access {
            Access::Yes => crate::outln!("  {feed:<11} the key may read them"),
            Access::Nothing(why) => crate::outln!("  {feed:<11} nothing to read now: {why}"),
            Access::Partial => crate::outln!(
                "  {feed:<11} the key may read them, but the tool warned that its answer is only \
                 a part. Look at the tool: one of its stores may be slow or off"
            ),
            Access::Without(why) => {
                crate::outln!("  {feed:<11} the key may read them, but {why}");
            }
            Access::No(problem) => {
                crate::outln!("  {feed:<11} not read: {problem}");
                refused.push(feed);
            }
        }
    }
    match &checked.write_back {
        None => {}
        Some(Access::Yes | Access::Partial | Access::Nothing(_) | Access::Without(_)) => {
            crate::outln!("  runs        the tool takes them");
        }
        Some(Access::No(problem)) => {
            crate::outln!("  runs        not sent: {problem}");
            refused.push("runs");
        }
    }
    if !refused.is_empty() {
        bail!(
            "connector '{name}' can not do all that the file asks for: {}. The lines above say why \
             and what to do",
            refused.join(", ")
        );
    }
    crate::outln!("Connector '{name}' works.");
    Ok(())
}

/// The connectors file: `flag`, else the one the variable names, else the
/// one in the home folder.
fn read(flag: Option<PathBuf>) -> Result<Connectors> {
    let path = tumult_connect::named_file(flag)
        .or_else(tumult_connect::home_file)
        .context("no home folder was found. Name the connectors file with --file")?;
    Ok(Connectors::read(&path)?)
}

fn describe(connector: &Connector) {
    let reads: Vec<&str> = connector.read.iter().map(|feed| feed.name()).collect();
    let write_back = match &connector.write_back {
        Some(back) => format!("runs go to {}", back.url),
        None => "off".to_string(),
    };
    crate::outln!("{} ({})", connector.name, connector.kind.title());
    crate::outln!("  address     {}", connector.url);
    crate::outln!("  environment {}", connector.environment);
    crate::outln!("  key file    {}", connector.key_file.display());
    crate::outln!("  reads       {}", reads.join(", "));
    crate::outln!("  write back  {write_back}");
}

fn with_roles(roles: &[OutsideText]) -> String {
    if roles.is_empty() {
        return String::new();
    }
    let roles: Vec<&str> = roles.iter().map(OutsideText::as_str).collect();
    format!(" ({})", roles.join(", "))
}
