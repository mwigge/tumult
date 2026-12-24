//! `tumult dora export` as the real binary: each export prints the file
//! the daemon serves for it. The router of the daemon runs on loopback,
//! over a lake in the lab with the register of one legal entity. The
//! catalogue and the OSCAL files come from the registry in the binary and
//! need no daemon; the results come from the daemon; `roi` is
//! `tumult roi export`.
#![cfg(unix)]

mod lab;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;

use lab::{fatal_error, Lab};

const LEI: &str = "529900T8BM49AURSDO55";

/// One legal entity with two functions, in the form the register of
/// information takes.
const ORG_YAML: &str = "\
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    profile: full
functions:
  - id: cif-0042
    name: Checkout
    tier: critical
    licensed_activities: [payment-services]
    impact: high
    reasons: customer payments
    last_assessed: 2026-09-01
    rto_s: 7200
    roi_code: F1
    services: [checkout]
  - id: cif-0043
    name: Ledger
    tier: other
    licensed_activities: [eba_TA:x162]
    roi_code: F2
";

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Assert that `output` is a success and give its stdout.
fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        stdout(output),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout(output)
}

/// A lab with `org.yaml`, and a lake that holds its register.
fn lab_with_register() -> (Lab, PathBuf) {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("org.yaml"), ORG_YAML).expect("org file");
    let declared = tumult_compliance::dora::register::parse(ORG_YAML).expect("a register");
    let lake = lab.path("served.duckdb");
    let store = tumult_lake::Store::open(&lake).expect("a new lake");
    let at = chrono::Utc::now().timestamp_nanos_opt().expect("a time");
    store
        .writer()
        .expect("a writer")
        .sync_ict_register(&declared.ict, at)
        .expect("the register");
    (lab, lake)
}

/// The router of the daemon over `lake`, with the org file of the lab, on
/// a loopback port: its base URL, and the runtime that serves it.
fn serve(lab: &Lab, lake: &Path) -> (String, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    let reports = lab.path("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let score = tumult_api::score::ScoreRuntime::open(
        Some(lab.path("org.yaml")),
        None,
        std::time::Duration::ZERO,
        chrono::Utc::now().timestamp_nanos_opt().expect("a time"),
    );
    let state = tumult_api::ApiState::new(
        lake.to_path_buf(),
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        None,
        None,
        None,
        false,
    )
    .with_score_runtime(Arc::new(score));
    let base = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let addr = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            axum::serve(listener, tumult_api::router(state))
                .await
                .expect("the API serves");
        });
        format!("http://{addr}")
    });
    (base, runtime)
}

/// The body the daemon answers at `path`.
fn served(runtime: &tokio::runtime::Runtime, base: &str, path: &str) -> String {
    runtime.block_on(async {
        let resp = reqwest::get(format!("{base}{path}"))
            .await
            .expect("an answer");
        let status = resp.status();
        let body = resp.text().await.expect("a body");
        assert_eq!(status, 200, "{path}: {body}");
        body
    })
}

#[test]
fn the_catalogue_and_the_oscal_files_print_as_the_daemon_serves_them() {
    let (lab, lake) = lab_with_register();
    let (base, runtime) = serve(&lab, &lake);
    let exports: [(&[&str], &str); 4] = [
        (&["catalog"], "/api/dora/export/catalog"),
        (&["oscal"], "/api/dora/export/oscal"),
        (
            &["oscal", "--profile", "core"],
            "/api/dora/export/oscal?profile=core",
        ),
        (
            &["oscal", "--profile", "full"],
            "/api/dora/export/oscal?profile=full",
        ),
    ];

    for (args, path) in exports {
        let command = [&["dora", "export"][..], args].concat();
        // No daemon is named, and the lake of the lab is never opened.
        let printed = ok(&lab.tumult(&command));
        assert!(printed == served(&runtime, &base, path), "{command:?}");
    }
    assert!(!lab.path("lake.duckdb").exists(), "an export opens no lake");
}

#[test]
fn out_writes_the_file_and_says_where() {
    let lab = Lab::with_state("ok");

    let said = ok(&lab.tumult(&["dora", "export", "catalog", "--out", "catalogue.json"]));

    assert_eq!(said, "wrote the DORA catalogue to catalogue.json\n");
    let written = std::fs::read_to_string(lab.path("catalogue.json")).expect("the file");
    assert!(written == ok(&lab.tumult(&["dora", "export", "catalog"])));
    let said = ok(&lab.tumult(&["dora", "export", "oscal", "--out", "catalog.json"]));
    assert_eq!(said, "wrote the OSCAL catalog to catalog.json\n");
    let said = ok(&lab.tumult(&[
        "dora",
        "export",
        "oscal",
        "--profile",
        "core",
        "--out",
        "core.json",
    ]));
    assert_eq!(said, "wrote the OSCAL profile core to core.json\n");
}

#[test]
fn the_results_print_what_the_daemon_answers() {
    let (lab, lake) = lab_with_register();
    let (base, runtime) = serve(&lab, &lake);
    // A past year is scored at its end, so two answers are the same.
    let answered = served(
        &runtime,
        &base,
        &format!("/api/dora/export/results?lei={LEI}&year=2025"),
    );
    assert!(answered.contains("\"assessment-results\""), "{answered}");

    let args = ["dora", "export", "results", "--lei", LEI, "--year", "2025"];
    let by_flag = ok(&lab
        .command(&[&args[..], &["--daemon-url", &base]].concat())
        .output()
        .expect("run tumult"));
    let by_env = ok(&lab
        .command(&args)
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult"));
    let said = ok(&lab
        .command(&[&args[..], &["--out", "results.json"]].concat())
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult"));

    assert!(by_flag == answered, "--daemon-url");
    assert!(by_env == answered, "TUMULT_DAEMON_URL");
    assert_eq!(said, "wrote the OSCAL results to results.json\n");
    let written = std::fs::read_to_string(lab.path("results.json")).expect("the file");
    assert!(written == answered, "--out");
}

/// Each flag of the command goes to the daemon as the query of the route.
/// One environment makes the view scoped, as it does for `/api/dora`.
#[test]
fn the_results_ask_the_daemon_for_the_view_the_flags_name() {
    let (lab, lake) = lab_with_register();
    let (base, runtime) = serve(&lab, &lake);
    let answered = served(
        &runtime,
        &base,
        "/api/dora/export/results?profile=simplified&env=prod&year=2025",
    );

    let printed = ok(&lab
        .command(&[
            "dora",
            "export",
            "results",
            "--profile",
            "simplified",
            "--env",
            "prod",
            "--year",
            "2025",
        ])
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult"));

    assert!(printed == answered, "{printed}");
    for prop in ["\"profile\"", "\"simplified\"", "\"scoped\""] {
        assert!(printed.contains(prop), "{prop}: {printed}");
    }
}

#[test]
fn the_results_need_a_daemon_and_say_what_it_refused() {
    let (lab, lake) = lab_with_register();

    let output = lab.tumult(&["dora", "export", "results"]);
    assert_eq!(output.status.code(), Some(1));
    let error = fatal_error(&output.stderr);
    assert!(
        error.starts_with("this command asks the Tumult daemon, the server behind Krönika, ")
            && error.contains("export TUMULT_DAEMON_URL="),
        "{error}"
    );

    let (base, _runtime) = serve(&lab, &lake);
    let output = lab
        .command(&["dora", "export", "results", "--lei", "506700GE1G29325QX363"])
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "the Tumult daemon answered: legal entity '506700GE1G29325QX363' is not registered (HTTP \
         400 Bad Request)"
    );
    assert!(output.stdout.is_empty());
}

/// `dora export roi` is the command `roi export`: the same file, the same
/// warnings, the same refusal, and the file of the daemon on that org file.
#[test]
fn the_roi_export_is_the_command_roi_export() {
    let (lab, lake) = lab_with_register();
    let (base, runtime) = serve(&lab, &lake);

    let alias = lab.tumult(&["dora", "export", "roi", "org.yaml"]);
    let command = lab.tumult(&["roi", "export", "org.yaml"]);

    assert!(ok(&alias) == ok(&command));
    assert_eq!(alias.stderr, command.stderr);
    assert!(ok(&alias) == served(&runtime, &base, "/api/dora/export/roi"));

    let faulty = ORG_YAML.replace("    roi_code: F1\n", "");
    std::fs::write(lab.path("faulty.yaml"), faulty).expect("org file");
    let alias = lab.tumult(&["dora", "export", "roi", "faulty.yaml", "--lei", LEI]);
    let command = lab.tumult(&["roi", "export", "faulty.yaml", "--lei", LEI]);
    assert_eq!(alias.status.code(), Some(1));
    assert_eq!(command.status.code(), Some(1));
    assert_eq!(fatal_error(&alias.stderr), fatal_error(&command.stderr));
    assert!(alias.stdout.is_empty());
}
