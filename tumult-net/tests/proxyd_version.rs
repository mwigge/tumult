//! `tumult-net-proxyd --version`, which shows that the program starts on a
//! machine.

use std::process::Command;

#[test]
fn it_says_its_name_and_its_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_tumult-net-proxyd"))
        .arg("--version")
        .output()
        .expect("run tumult-net-proxyd");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("tumult-net-proxyd {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(output.stderr.is_empty(), "no log lines");
}
