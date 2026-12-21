//! `tumult tools check-host` says whether the tool policy the CLI reads
//! lists a host for HTTP steps, and writes nothing. A lab asks it before a
//! run when the system has a policy file that the lab may not write.
#![cfg(unix)]

mod lab;

use lab::{fatal_error, Lab};

#[test]
fn check_host_says_whether_the_policy_lists_a_host_and_changes_nothing() {
    let lab = Lab::with_state("ok");
    let added = lab
        .command(&["tools", "allow-host", "shop:5000"])
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult");
    assert!(added.status.success(), "{}", fatal_error(&added.stderr));
    let before = std::fs::read(lab.path(".tumult/tools.toon")).expect("the policy file");

    let listed = lab.tumult(&["tools", "check-host", "shop:5000"]);
    let missing = lab.tumult(&["tools", "check-host", "orders:8080"]);

    assert!(listed.status.success(), "{}", fatal_error(&listed.stderr));
    assert!(!missing.status.success());
    let said = fatal_error(&missing.stderr);
    assert!(said.contains("orders:8080"), "{said}");
    assert!(
        said.contains("tumult tools allow-host orders:8080"),
        "{said}"
    );
    assert_eq!(
        std::fs::read(lab.path(".tumult/tools.toon")).expect("the policy file"),
        before
    );
}

#[test]
fn check_host_refuses_a_host_that_is_no_host() {
    let lab = Lab::with_state("ok");

    let output = lab.tumult(&["tools", "check-host", "http://shop:5000/path"]);

    assert!(!output.status.success());
}

#[test]
fn check_host_asks_for_one_host_when_given_a_pattern() {
    let lab = Lab::with_state("ok");

    let output = lab.tumult(&["tools", "check-host", "*.shop.example"]);

    assert!(!output.status.success());
    let said = fatal_error(&output.stderr);
    assert!(said.contains("is a pattern: name one host"), "{said}");
}

#[test]
fn check_host_fails_when_no_policy_file_lists_the_host() {
    let lab = Lab::with_state("ok");
    assert!(!lab.path(".tumult/tools.toon").exists());

    let output = lab.tumult(&["tools", "check-host", "shop:5000"]);

    assert!(!output.status.success(), "no file lists the host");
    let said = fatal_error(&output.stderr);
    assert!(said.contains("tumult tools allow-host shop:5000"), "{said}");
}

/// `--policy` names the file of a service, and `--seat service` judges
/// with the rules of a service: a file that names this machine without a
/// port is not one a service takes.
#[test]
fn check_host_judges_the_file_of_a_service_with_the_rules_of_a_service() {
    let lab = Lab::with_state("ok");
    let file = lab.path("service.toon");
    std::fs::write(&file, "http_hosts[1]: \"shop:5000\"\n").expect("a policy file");
    let open = lab.path("open.toon");
    std::fs::write(&open, "http_hosts[2]: \"shop:5000\",localhost\n").expect("a policy file");
    let file_text = file.to_str().unwrap();
    let open_text = open.to_str().unwrap();

    let listed = lab.tumult(&[
        "tools",
        "check-host",
        "shop:5000",
        "--policy",
        file_text,
        "--seat",
        "service",
    ]);
    let missing = lab.tumult(&[
        "tools",
        "check-host",
        "orders:8080",
        "--policy",
        file_text,
        "--seat",
        "service",
    ]);
    let on_the_cli = lab.tumult(&["tools", "check-host", "shop:5000", "--policy", open_text]);
    let on_a_service = lab.tumult(&[
        "tools",
        "check-host",
        "shop:5000",
        "--policy",
        open_text,
        "--seat",
        "service",
    ]);
    let no_file = lab.tumult(&[
        "tools",
        "check-host",
        "shop:5000",
        "--policy",
        lab.path("none.toon").to_str().unwrap(),
    ]);

    assert!(listed.status.success(), "{}", fatal_error(&listed.stderr));
    let said = fatal_error(&missing.stderr);
    assert!(!missing.status.success(), "{said}");
    assert!(
        said.contains(&format!(
            "tumult tools allow-host orders:8080 --policy {file_text}"
        )),
        "{said}"
    );
    assert!(
        on_the_cli.status.success(),
        "{}",
        fatal_error(&on_the_cli.stderr)
    );
    let said = fatal_error(&on_a_service.stderr);
    assert!(!on_a_service.status.success(), "{said}");
    assert!(
        said.contains("not valid") && said.contains("line 1"),
        "{said}"
    );
    assert!(!no_file.status.success());
    assert!(
        fatal_error(&no_file.stderr).contains("does not exist"),
        "{}",
        fatal_error(&no_file.stderr)
    );
}
