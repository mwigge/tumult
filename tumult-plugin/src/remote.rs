//! A bundled script, made into one program for another host.
//!
//! The SSH plugin runs an action or a probe of a bundled script plugin on
//! a remote host: it sends this program to `sh -s` there and installs
//! nothing. The program is each argument as a quoted assignment, then the
//! script with the text of each file it loads in place of the line that
//! loads it.
//!
//! The arguments are checked against the declarations of the function, as
//! for a step on this host. A path argument is refused: the folder for
//! files is on this host. A remote step gets no folder of the run, so a
//! script that needs one stops with its own message.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::path::{Component, Path, PathBuf};

use crate::declared::check_declared;
use crate::discovery::DiscoveredPlugin;
use crate::manifest::ArgumentType;

/// The program that runs `function` of the bundled `plugin` with
/// `arguments` in a shell that reads it from its input.
///
/// # Errors
///
/// Returns why it can not run on another host: the function is unknown,
/// an argument is refused by its declaration, is a path or holds a NUL,
/// or the script loads a file that is not in its tree or reads its own
/// folder.
pub fn program_of<S: BuildHasher>(
    plugin: &DiscoveredPlugin,
    function: &str,
    arguments: &HashMap<String, String, S>,
) -> Result<String, String> {
    let name = &plugin.manifest.name;
    let declared = plugin
        .manifest
        .function(function)
        .ok_or_else(|| format!("{name} has no action or probe {function}"))?;
    check_arguments(name, function, declared.arguments, arguments, true)?;
    let script = plugin
        .text_of(declared.script)
        .ok_or_else(|| format!("{name}::{function}: its script is not in the plugin"))?;
    let body = with_loaded_files(plugin, declared.script, script)?;
    let mut names: Vec<&String> = arguments.keys().collect();
    names.sort();
    let mut program = String::new();
    for argument in names {
        let value = &arguments[argument];
        let _ = writeln!(
            program,
            "TUMULT_{}={}",
            argument.to_uppercase(),
            quoted(value)
        );
    }
    program.push_str(&body);
    Ok(program)
}

/// Check `arguments` of `plugin::function` for another host: against its
/// declarations, with no path and no NUL. A value with a `${...}` in it
/// is checked only when `filled`.
///
/// # Errors
///
/// Returns the reason to refuse the first argument it refuses.
pub fn check_arguments<S: BuildHasher>(
    plugin: &str,
    function: &str,
    declared: &[crate::manifest::ScriptArgument],
    arguments: &HashMap<String, String, S>,
    filled: bool,
) -> Result<(), String> {
    let mut names: Vec<&String> = arguments.keys().collect();
    names.sort();
    for argument in &names {
        let is_name = argument
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !argument.is_empty();
        if !is_name {
            return Err(format!("invalid argument name '{argument}'"));
        }
    }
    check_declared(plugin, function, declared, arguments, filled).map_err(|r| r.to_string())?;
    for argument in names {
        if arguments[argument].contains('\0') {
            return Err(format!(
                "invalid argument `{argument}`: it holds a NUL byte"
            ));
        }
        let path = declared
            .iter()
            .any(|d| d.name == *argument && d.kind == ArgumentType::Path);
        if path {
            return Err(format!(
                "invalid argument `{argument}`: a file argument runs on this host only, as \
                 the folder for files is here"
            ));
        }
    }
    Ok(())
}

/// `value` in single quotes, each single quote of it closed, escaped and
/// opened again. The shell reads it as the plain text `value`.
#[must_use]
pub fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The line of a script that keeps its folder, to load a file from it.
const SCRIPT_DIR: &str = "SCRIPT_DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"";

/// `script` with the text of each file it loads (`. "$(dirname "$0")/..."`
/// or `. "${SCRIPT_DIR}/..."`) in place of the line that loads it.
fn with_loaded_files(
    plugin: &DiscoveredPlugin,
    script_path: &Path,
    script: &str,
) -> Result<String, String> {
    let folder = script_path.parent().unwrap_or(Path::new(""));
    let mut body = String::new();
    for line in script.lines() {
        // The folder of the script, which only the lines that load a file
        // read: those lines are replaced below.
        if line.trim() == SCRIPT_DIR {
            continue;
        }
        let loaded = line
            .trim()
            .strip_prefix(". \"$(dirname \"$0\")/")
            .or_else(|| line.trim().strip_prefix(". \"${SCRIPT_DIR}/"))
            .and_then(|rest| rest.strip_suffix('"'));
        let Some(relative) = loaded else {
            body.push_str(line);
            body.push('\n');
            continue;
        };
        let file = in_tree(&folder.join(relative))
            .ok_or_else(|| format!("{relative} is outside the plugin"))?;
        let text = text_in_tree(plugin, &file)
            .ok_or_else(|| format!("{relative} is not in the plugin"))?;
        body.push_str(text);
        // A file that does not end its last line gets one end more; an
        // empty line is no command.
        body.push('\n');
    }
    let reads_its_folder = body
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .any(|line| line.contains("dirname \"$0\"") || line.contains("SCRIPT_DIR"));
    if reads_its_folder {
        return Err(format!(
            "{} reads its own folder, so it runs on this host only",
            script_path.display()
        ));
    }
    Ok(body)
}

/// `path`, from the folder of the plugin, with its `..` taken out. It may
/// climb one folder out of the plugin, to the shared `lib` of the bundled
/// plugins: the result then starts with `..`.
fn in_tree(path: &Path) -> Option<PathBuf> {
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    let mut above = 0;
    for part in path.components() {
        match part {
            Component::Normal(name) => parts.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop().is_none() {
                    above += 1;
                }
            }
            _ => return None,
        }
    }
    if above > 1 {
        return None;
    }
    let mut settled = PathBuf::new();
    for _ in 0..above {
        settled.push("..");
    }
    settled.extend(parts);
    Some(settled)
}

/// The text of `file` from the folder of `plugin`, or of the shared folder
/// above it when `file` starts with `..`.
fn text_in_tree<'a>(plugin: &'a DiscoveredPlugin, file: &Path) -> Option<&'a str> {
    if let Ok(shared) = file.strip_prefix("..") {
        let wanted = shared.to_str()?;
        return plugin
            .tree
            .files()
            .iter()
            .find(|f| f.path == wanted)
            .and_then(|f| std::str::from_utf8(&f.bytes).ok());
    }
    plugin.text_of(file)
}

#[cfg(test)]
mod tests;
