//! What a step gets from a `file` secret.
//!
//! The binary runs a real `sh` step in the lab. The secret file ends with a
//! line ending, as `echo` and most editors write it, and the step prints the
//! value it gets between brackets.
#![cfg(unix)]

mod lab;

use lab::{experiment, result, step, with_block, Lab};

/// Run a step that prints the `token` secret, read from a file that holds
/// `text`, both from its environment variable and from its placeholder.
fn printed_secret(text: &str) -> String {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("token.txt"), text).expect("secret file");
    let secrets = format!(
        "secrets:\n  file:\n    token:\n      type: file\n      path: \"{}\"\n",
        lab.path("token.txt").display()
    );
    let show = step(
        "show",
        "action",
        r#"printf '[%s|%s]' \"$TUMULT_SECRET_FILE_TOKEN\" \"${secrets.file.token}\""#,
    );
    let definition = with_block(&experiment(&show, ""), &secrets);

    let output = lab.run_command(&definition).output().expect("run tumult");

    let journal = lab.journal(&output);
    result(&journal.method_results, "show")
        .output
        .unwrap_or_default()
}

#[test]
fn a_file_secret_reaches_the_step_without_the_newline_that_ends_the_file() {
    assert_eq!(printed_secret("s3cr3t\n"), "[s3cr3t|s3cr3t]");
}

#[test]
fn a_file_secret_reaches_the_step_without_a_windows_line_ending() {
    assert_eq!(printed_secret("s3cr3t\r\n"), "[s3cr3t|s3cr3t]");
}

#[test]
fn a_file_secret_that_ends_with_two_newlines_keeps_one() {
    assert_eq!(printed_secret("s3cr3t\n\n"), "[s3cr3t\n|s3cr3t\n]");
}
