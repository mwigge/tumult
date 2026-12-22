//! What a manifest of a plugin leaves out, for `tumult tools allow-plugin`.
//!
//! A function runs with the arguments and the programs its manifest
//! declares and with nothing else. A manifest written for 3.1.1 declares
//! neither, so its steps are refused, or fail halfway when the script
//! misses a program. The admin learns that here, not in a run.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result};

use tumult_core::spawn::environment::OPERATOR_SETTINGS;
use tumult_plugin::manifest::{ScriptArgument, ScriptPluginManifest};

/// The variables that Tumult gives a script besides its arguments.
const GIVEN_BY_TUMULT: [&str; 2] = ["TUMULT_RUN_DIR", "TUMULT_FILES_DIR"];

/// The starts of the names of the variables that Tumult gives a script: the
/// event of a control, and the values of the experiment.
const GIVEN_PREFIXES: [&str; 3] = ["TUMULT_CONTROL_", "TUMULT_CONFIG_", "TUMULT_SECRET_"];

/// One line for each function of `manifest` that declares no program, and
/// one for each that reads a `TUMULT_` argument it does not declare. Only
/// the script of the function is read: a file it sources may read more.
///
/// # Errors
///
/// Returns an error when a script in `folder` can not be read.
pub(super) fn gaps(folder: &Path, manifest: &ScriptPluginManifest) -> Result<Vec<String>> {
    let actions = manifest
        .actions
        .iter()
        .map(|a| (&a.name, &a.script, &a.programs, &a.arguments));
    let probes = manifest
        .probes
        .iter()
        .map(|p| (&p.name, &p.script, &p.programs, &p.arguments));
    let mut found = Vec::new();
    for (name, script, programs, arguments) in actions.chain(probes) {
        if programs.is_empty() {
            found.push(format!(
                "the function '{name}' declares no program, so its script finds only the \
                 builtins of the shell: name each program it starts under `programs`"
            ));
        }
        let path = folder.join(script);
        // A script may hold bytes that are not UTF-8, in a comment say.
        let bytes = std::fs::read(&path)
            .with_context(|| format!("can not read the script {}", path.display()))?;
        let undeclared = undeclared_arguments(&String::from_utf8_lossy(&bytes), arguments);
        if !undeclared.is_empty() {
            found.push(format!(
                "the function '{name}' reads {}, which its manifest does not declare: a step that \
                 gives one is refused until it is under `arguments`",
                undeclared.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(found)
}

/// The `TUMULT_` variables that the shell script `text` reads and that are
/// neither one of `arguments`, given by Tumult, nor set by the script.
fn undeclared_arguments(text: &str, arguments: &[ScriptArgument]) -> BTreeSet<String> {
    let code: Vec<&str> = text
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .collect();
    let declared = |name: &str| {
        arguments
            .iter()
            .any(|argument| format!("TUMULT_{}", argument.name.to_uppercase()) == name)
    };
    let given = |name: &str| {
        GIVEN_BY_TUMULT.contains(&name)
            || OPERATOR_SETTINGS.contains(&name)
            || GIVEN_PREFIXES.iter().any(|start| name.starts_with(start))
    };
    let set_here = |name: &str| {
        code.iter().any(|line| {
            line.strip_prefix("export ")
                .unwrap_or(line)
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('='))
        })
    };
    code.iter()
        .flat_map(|line| variables_read(line))
        .filter(|name| !declared(name) && !given(name) && !set_here(name))
        .map(str::to_string)
        .collect()
}

/// The `TUMULT_` variables that `line` reads, as `$NAME`, `${NAME...}` or
/// `${#NAME}`.
fn variables_read(line: &str) -> impl Iterator<Item = &str> {
    line.split('$').skip(1).filter_map(|after| {
        let after = after.strip_prefix('{').unwrap_or(after);
        let after = after.strip_prefix('#').unwrap_or(after);
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..end];
        (name.len() > "TUMULT_".len() && name.starts_with("TUMULT_")).then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declares(names: &[&str]) -> Vec<ScriptArgument> {
        names
            .iter()
            .map(|name| {
                toon_format::decode_default(&format!("name: {name}\ntype: text\n"))
                    .expect("an argument")
            })
            .collect()
    }

    fn undeclared(text: &str, names: &[&str]) -> Vec<String> {
        undeclared_arguments(text, &declares(names))
            .into_iter()
            .collect()
    }

    #[test]
    fn a_script_reads_a_variable_in_each_form_of_the_shell() {
        let script = "\
QUEUE=\"${TUMULT_QUEUE:?no queue}\"
echo $TUMULT_ZONE \"${#TUMULT_LABEL}\" ${TUMULT_SIZE%k}
";
        assert_eq!(
            undeclared(script, &["zone"]),
            ["TUMULT_LABEL", "TUMULT_QUEUE", "TUMULT_SIZE"]
        );
        assert!(undeclared(script, &["zone", "queue", "label", "size"]).is_empty());
    }

    #[test]
    fn what_tumult_gives_or_the_script_sets_or_only_a_comment_names_is_no_gap() {
        let script = "\
# ${TUMULT_IN_A_COMMENT}
  # and $TUMULT_INDENTED
TUMULT_OWN=1
export TUMULT_EXPORTED=2
echo \"$TUMULT_OWN $TUMULT_EXPORTED $TUMULT_RUN_DIR $TUMULT_FILES_DIR\"
echo \"$TUMULT_CONTROL_EVENT $TUMULT_CONFIG_ZONE $TUMULT_SECRET_KEY $TUMULT_PUMBA_IMAGE\"
echo \"$TUMULT_ $HOME $MY_TUMULT_X TUMULT_PLAIN\"
";
        assert!(
            undeclared(script, &[]).is_empty(),
            "{:?}",
            undeclared(script, &[])
        );
        // A name that starts as one that is set is another variable.
        assert_eq!(
            undeclared("TUMULT_A=1\necho $TUMULT_AB", &[]),
            ["TUMULT_AB"]
        );
    }
}
